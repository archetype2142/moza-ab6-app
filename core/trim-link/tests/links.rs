//! Remote and Local over ephemeral ports only: these tests never touch 47615/47616/47617.

use std::net::{Ipv4Addr, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use trim_link::{Link, Local, Remote, RemotePorts};
use trim_proto::*;

/// A Remote on ephemeral ports, plus a socket standing in for PC Viewer's stick port.
fn remote() -> (Remote, UdpSocket) {
    let viewer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    viewer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let stick = viewer.local_addr().unwrap().port();
    let r = Remote::bind_ports(RemotePorts { telemetry: 0, ffb: 0, stick }).unwrap();
    let (t, f) = r.local_ports();
    for p in [t, f, stick] {
        assert!(![PORT_TELEMETRY, PORT_STICK, PORT_FFB].contains(&p), "a test got a live port");
    }
    (r, viewer)
}

/// Polls until `n` messages arrived or 2 s passed.
fn poll_n(link: &mut impl Link, n: usize) -> Vec<Message> {
    let start = Instant::now();
    let mut got = Vec::new();
    while got.len() < n && start.elapsed() < Duration::from_secs(2) {
        got.extend(link.poll());
        std::thread::sleep(Duration::from_millis(2));
    }
    got
}

#[test]
fn remote_receives_telemetry_and_ffb() {
    let (mut r, _viewer) = remote();
    let (t, f) = r.local_ports();
    let pc = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    pc.send_to(br#"{"sim":{"ias":120,"src":"dcs"},"n":1,"s":7}"#, (Ipv4Addr::LOCALHOST, t)).unwrap();
    // the same packet from a second PC Viewer window: dropped
    pc.send_to(br#"{"sim":{"ias":120,"src":"dcs"},"n":1,"s":7}"#, (Ipv4Addr::LOCALHOST, t)).unwrap();
    pc.send_to(br#"{"games":[{"id":"dcs","name":"DCS World"}],"s":7}"#, (Ipv4Addr::LOCALHOST, t)).unwrap();
    pc.send_to(b"{\"t\":\"ffb\",\"op\":\"hb\"}\n{\"t\":\"ffb\",\"op\":\"gain\",\"gain\":128}", (Ipv4Addr::LOCALHOST, f)).unwrap();
    let got = poll_n(&mut r, 4);
    std::thread::sleep(Duration::from_millis(50));
    let mut got = got;
    got.extend(r.poll());
    assert_eq!(got.len(), 4, "{got:?}");
    let Message::Telemetry(tm) = &got[0] else { panic!("{got:?}") };
    assert_eq!(tm.sim.ias, 120.0);
    assert!(tm.sim.is_dcs());
    assert!(matches!(&got[1], Message::Games(g) if g.games[0].id == "dcs"));
    assert_eq!(got[2], Message::Ffb(FfbOp::Heartbeat));
    assert_eq!(got[3], Message::Ffb(FfbOp::Gain(128.0)));
    assert!(r.poll().is_empty());
}

#[test]
fn remote_sends_stick_and_events_only() {
    let (mut r, viewer) = remote();
    r.send(Message::Stick(StickFrame::RELEASED));
    r.send(Message::Ffb(FfbOp::Heartbeat)); // not for the PC: ignored
    r.send(Message::Event(SimEvent { name: "GEAR_TOGGLE".into(), value: 0 }));
    let mut buf = [0u8; 2048];
    let n = viewer.recv(&mut buf).unwrap();
    assert_eq!(
        &buf[..n],
        br#"{"t":"j","a":[32768,32768,32768,32768,32768,32768,0,0],"b":[0,0,0,0],"h":-1}"#
    );
    let n = viewer.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n], br#"{"t":"se","e":"GEAR_TOGGLE","v":0}"#);
    viewer.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    assert!(viewer.recv(&mut buf).is_err(), "nothing else was sent");
}

#[test]
fn remote_refuses_a_taken_port() {
    let (r, _v) = remote();
    let (t, _) = r.local_ports();
    assert!(Remote::bind_ports(RemotePorts { telemetry: t, ffb: 0, stick: 9 }).is_err());
}

/// A fake sim: hands out queued messages and records events.
struct Fake {
    queue: Vec<Message>,
    events: Arc<Mutex<Vec<SimEvent>>>,
}

impl trim_sims::Sim for Fake {
    fn poll(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.queue)
    }
    fn event(&mut self, e: &SimEvent) {
        self.events.lock().unwrap().push(e.clone());
    }
}

#[test]
fn local_polls_sims_and_forwards_events() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let tel = |n| Message::Telemetry(Telemetry { session: Some(1), seq: n, sim: SimData::default() });
    let fake = Fake { queue: vec![tel(1), tel(1), tel(2)], events: events.clone() };
    let mut l = Local::with(vec![Box::new(fake)]);
    let got = l.poll();
    assert_eq!(got, vec![tel(1), tel(2)], "the duplicate is dropped");
    l.send(Message::Event(SimEvent { name: "AP_MASTER".into(), value: 0 }));
    l.send(Message::Stick(StickFrame::RELEASED));
    assert_eq!(events.lock().unwrap().as_slice(), &[SimEvent { name: "AP_MASTER".into(), value: 0 }]);
}
