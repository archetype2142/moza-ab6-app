//! Slow device work (serial settings, lights) off the loop and the UI: one thread, jobs keyed by target, a new job
//! for a target replacing the one still waiting (a colour-wheel drag becomes one write).

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    jobs: HashMap<String, (Instant, Job)>,
    stop: bool,
}

#[derive(Clone)]
pub struct Writer {
    q: Arc<(Mutex<Queue>, Condvar)>,
}

impl Writer {
    pub fn start(name: &str) -> Writer {
        let w = Writer { q: Arc::new((Mutex::new(Queue::default()), Condvar::new())) };
        let q = w.q.clone();
        let _ = std::thread::Builder::new().name(name.into()).spawn(move || loop {
            let job = {
                let (m, cv) = &*q;
                let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if g.stop {
                        return;
                    }
                    let now = Instant::now();
                    let due = g.jobs.iter().filter(|(_, (at, _))| *at <= now).min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone());
                    if let Some(k) = due {
                        break g.jobs.remove(&k).map(|(_, j)| j);
                    }
                    let wait = g.jobs.values().map(|(at, _)| at.saturating_duration_since(now)).min().unwrap_or(Duration::from_secs(1));
                    g = cv.wait_timeout(g, wait).map(|r| r.0).unwrap_or_else(|e| e.into_inner().0);
                }
            };
            if let Some(j) = job {
                j();
            }
        });
        w
    }

    /// Runs `job` after `delay`, unless another job for `key` comes first.
    pub fn schedule(&self, key: &str, delay: Duration, job: impl FnOnce() + Send + 'static) {
        let (m, cv) = &*self.q;
        m.lock().unwrap_or_else(|e| e.into_inner()).jobs.insert(key.to_string(), (Instant::now() + delay, Box::new(job)));
        cv.notify_all();
    }

    pub fn cancel(&self, key: &str) {
        self.q.0.lock().unwrap_or_else(|e| e.into_inner()).jobs.remove(key);
    }

    pub fn stop(&self) {
        let (m, cv) = &*self.q;
        m.lock().unwrap_or_else(|e| e.into_inner()).stop = true;
        cv.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn later_job_for_a_key_replaces_the_waiting_one() {
        let w = Writer::start("test writer");
        let n = Arc::new(AtomicU32::new(0));
        for i in 1..=5 {
            let n = n.clone();
            w.schedule("k", Duration::from_millis(30), move || n.store(i, Ordering::SeqCst));
        }
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(n.load(Ordering::SeqCst), 5);
        w.stop();
    }
}
