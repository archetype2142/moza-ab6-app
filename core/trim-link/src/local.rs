use crate::Ingest;
use std::time::Instant;
use trim_proto::Message;
use trim_sims::Sim;

/// The sims on this machine (Trim for Windows with the base on the PC).
pub struct Local {
    sims: Vec<Box<dyn Sim>>,
    ingest: Ingest,
    clock: Instant,
}

impl Local {
    /// Every sim this platform has (trim_sims::all()).
    pub fn new() -> Local {
        Local::with(trim_sims::all())
    }

    /// The given sims (tests).
    pub fn with(sims: Vec<Box<dyn Sim>>) -> Local {
        Local { sims, ingest: Ingest::new(), clock: Instant::now() }
    }
}

impl Default for Local {
    fn default() -> Self {
        Local::new()
    }
}

impl crate::Link for Local {
    fn poll(&mut self) -> Vec<Message> {
        let mut out = Vec::new();
        for s in &mut self.sims {
            out.extend(s.poll());
        }
        let now = self.clock.elapsed().as_secs_f64();
        crate::filter(&mut self.ingest, now, out)
    }

    /// Sim events go to every sim (each ignores what isn't its own). Stick frames are for a joystick on another
    /// machine; here the sims read the base directly, so they're dropped.
    fn send(&mut self, m: Message) {
        if let Message::Event(e) = &m {
            for s in &mut self.sims {
                s.event(e);
            }
        }
    }
}
