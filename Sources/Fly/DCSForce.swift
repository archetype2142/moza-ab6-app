import Foundation
import Darwin
import simd

/// DCS World's own force feedback, relayed from the PC (docs/dcs-contract.md §2). DCS drives the PC's vJoy device
/// with DirectInput effects; the PC agent parses each operation and PC Viewer passes it on to 127.0.0.1:47617 as
/// one JSON line. Trim does not replay them onto the AB6 as PID effects: the AB6 only moves roll with a polar
/// constant force and pitch with a Y-only one (docs/moza-protocol.md), and DCS creates and frees effects freely,
/// which would run the base's effect pool dry. Instead every effect is computed here, ~120 times a second, into
/// one roll + pitch force that goes out through Trim's continuous force stream, with the Trim effects strength,
/// Stop force and the shake guard all still in charge.
///
/// Conventions: DirectInput units (-10000…10000). Polar direction is where the force comes from, 0 = forward:
/// 9000 pushes the stick left, 0 pushes it back, 18000 pushes it forward. A one-axis effect on X is polar 9000,
/// on Y polar 18000 (the AB6's own Y-only constant force: positive pushes forward). Output: x + pushes right,
/// y + pushes back, −1…1 before strength.
final class DCSForce: @unchecked Sendable {
    static let port: UInt16 = 47617

    enum Kind: String { case constant, ramp, square, sine, triangle, sawup, sawdown, spring, damper, inertia, friction }

    struct Condition { var cp = 0.0, pos = 0.0, neg = 0.0, psat = 1.0, nsat = 1.0, dead = 0.0 }

    struct Effect {
        var kind: Kind
        var duration: Double? = nil        // seconds; nil = infinite
        var gain = 1.0
        var dir = 0.0                      // degrees, where the force comes from
        var axes = 3
        var delay = 0.0
        var magnitude = 0.0                // constant; periodic amplitude
        var rampStart = 0.0, rampEnd = 0.0
        var offset = 0.0, phase = 0.0, period = 0.05
        var cond = [Condition(), Condition()]
        var attack = 1.0, attackTime = 0.0, fade = 1.0, fadeTime = 0.0
        var running = false
        var startedAt = 0.0
        var loops = 1
    }

    private let lock = NSLock()
    /// Every line as it arrived (the flight recorder). Called on the receive thread.
    var onLine: (([String: Any]) -> Void)?
    private var effects: [Int: Effect] = [:]
    private var deviceGain = 1.0
    private var paused = false
    private var lastLine = 0.0
    private var lines = 0
    private var fd: Int32 = -1

    /// True while DCS is sending (a line, heartbeats included, in the last 1.5 s). When it stops, every relayed
    /// effect stops with it.
    var active: Bool { lock.withLock { Date.timeIntervalSinceReferenceDate - lastLine < 1.5 } }
    var count: Int { lock.withLock { lines } }
    var runningEffects: Int { lock.withLock { effects.values.filter(\.running).count } }

    func start() {
        guard fd < 0 else { return }
        let s = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        guard s >= 0 else { return }
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = Self.port.bigEndian
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        let ok = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(s, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        guard ok == 0 else { close(s); return }
        fd = s
        let thread = Thread { [weak self] in
            var buf = [UInt8](repeating: 0, count: 65536)
            while true {
                let n = recv(s, &buf, buf.count, 0)
                if n <= 0 { if n < 0 && errno == EINTR { continue }; break }
                // one datagram may carry several lines
                for line in Data(buf[0..<n]).split(separator: UInt8(ascii: "\n")) {
                    guard let o = try? JSONSerialization.jsonObject(with: Data(line)) as? [String: Any] else { continue }
                    self?.onLine?(o)
                    self?.apply(o)
                }
            }
        }
        thread.name = "Trim DCS force"
        thread.qualityOfService = .userInteractive
        thread.start()
    }

    /// Stops and forgets every relayed effect (Stop force, or the relay went quiet).
    func clear() { lock.withLock { effects = [:] } }

    private func apply(_ o: [String: Any]) {
        guard (o["t"] as? String) == "ffb", let op = o["op"] as? String else { return }
        func n(_ k: String) -> Double { (o[k] as? NSNumber)?.doubleValue ?? 0 }
        func di(_ k: String) -> Double { max(-1, min(1, n(k) / 10000)) }
        let id = (o["id"] as? NSNumber)?.intValue ?? -1
        let now = Date.timeIntervalSinceReferenceDate
        lock.lock(); defer { lock.unlock() }
        lastLine = now
        lines += 1
        switch op {
        case "new":
            guard let k = (o["type"] as? String).flatMap(Kind.init(rawValue:)) else { return }
            effects[id] = Effect(kind: k)
        case "effect":
            guard var e = effects[id] else { return }
            let d = n("dur")
            e.duration = d < 0 || d >= 65535 ? nil : d / 1000
            e.gain = o["gain"] == nil ? 1 : max(0, min(1, n("gain") / 255))
            e.dir = n("dir") / 100
            e.axes = (o["axes"] as? NSNumber)?.intValue ?? 3
            e.delay = n("delay") / 1000
            effects[id] = e
        case "constant":
            effects[id]?.magnitude = di("mag")
        case "ramp":
            effects[id]?.rampStart = di("start"); effects[id]?.rampEnd = di("end")
        case "periodic":
            guard var e = effects[id] else { return }
            e.magnitude = abs(di("mag")); e.offset = di("offset")
            e.phase = n("phase") / 36000; e.period = max(0.002, n("period") / 1000)
            effects[id] = e
        case "condition":
            let axis = (o["axis"] as? NSNumber)?.intValue ?? 0
            guard effects[id] != nil, axis == 0 || axis == 1 else { return }
            effects[id]?.cond[axis] = Condition(cp: di("cp"), pos: di("pos"), neg: di("neg"),
                                                psat: o["psat"] == nil ? 1 : abs(di("psat")),
                                                nsat: o["nsat"] == nil ? 1 : abs(di("nsat")),
                                                dead: abs(di("dead")))
        case "envelope":
            guard var e = effects[id] else { return }
            e.attack = abs(di("attack")); e.attackTime = n("attack_ms") / 1000
            e.fade = abs(di("fade")); e.fadeTime = n("fade_ms") / 1000
            effects[id] = e
        case "start", "solo":
            if op == "solo" { for k in effects.keys { effects[k]?.running = false } }
            effects[id]?.running = true
            effects[id]?.startedAt = now
            effects[id]?.loops = max(1, (o["loops"] as? NSNumber)?.intValue ?? 1)
        case "stop":
            effects[id]?.running = false
        case "free":
            effects[id] = nil
        case "device":
            switch o["cmd"] as? String {
            case "reset": effects = [:]; paused = false
            case "stopall": for k in effects.keys { effects[k]?.running = false }
            case "pause": paused = true
            case "continue": paused = false
            default: break   // enable/disable: Trim never turns the AB6's actuators off (it takes the base's own spring with them)
            }
        case "gain":
            deviceGain = max(0, min(1, n("gain") / 255))
        default:
            break            // "hb" only refreshes lastLine
        }
    }

    /// The force DCS is asking for right now. `pos` −1…1 (x + right, y + back), `vel` and `acc` per second.
    /// nil while the relay is quiet.
    func force(now: Double, pos: SIMD2<Double>, vel: SIMD2<Double>, acc: SIMD2<Double>) -> SIMD2<Double>? {
        lock.lock(); defer { lock.unlock() }
        guard now - lastLine < 1.5 else {
            if !effects.isEmpty { effects = [:] }
            return nil
        }
        if paused { return .zero }
        var total = SIMD2<Double>(0, 0)
        for (id, e) in effects where e.running {
            var t = now - e.startedAt - e.delay
            if t < 0 { continue }
            if let d = e.duration {
                if t >= d * Double(e.loops) { effects[id]?.running = false; continue }
                t = t.truncatingRemainder(dividingBy: max(d, 0.001))
            }
            total += value(e, t: t, pos: pos, vel: vel, acc: acc) * e.gain
        }
        return total * deviceGain
    }

    private func value(_ e: Effect, t: Double, pos: SIMD2<Double>, vel: SIMD2<Double>, acc: SIMD2<Double>) -> SIMD2<Double> {
        switch e.kind {
        case .spring, .damper, .inertia, .friction:
            // per axis, like DirectInput: the metric is position, speed, acceleration or the sign of speed
            var out = SIMD2<Double>(0, 0)
            for axis in 0..<2 where e.axes & (1 << axis) != 0 {
                let c = e.cond[axis]
                let m: Double
                switch e.kind {
                case .spring: m = pos[axis]
                case .damper: m = vel[axis] / 4           // ~4 travel/s counts as full speed
                case .inertia: m = acc[axis] / 40
                default: m = max(-1, min(1, vel[axis] / 0.15))   // friction: soft sign of the speed
                }
                let d = m - c.cp
                var f = 0.0
                if d > c.dead { f = -min(c.psat, c.pos * (d - c.dead)) }
                else if d < -c.dead { f = min(c.nsat, -c.neg * (d + c.dead)) }
                out[axis] = f
            }
            return out
        default:
            var mag: Double
            switch e.kind {
            case .constant: mag = e.magnitude
            case .ramp:
                let d = e.duration ?? 1
                mag = e.rampStart + (e.rampEnd - e.rampStart) * min(1, t / max(d, 0.001))
            default:
                let p = (t / e.period + e.phase).truncatingRemainder(dividingBy: 1)
                let w: Double
                switch e.kind {
                case .square: w = p < 0.5 ? 1 : -1
                case .sine: w = sin(p * 2 * .pi)
                case .triangle: w = p < 0.5 ? 4 * p - 1 : 3 - 4 * p
                case .sawup: w = 2 * p - 1
                default: w = 1 - 2 * p   // sawdown
                }
                mag = e.offset + e.magnitude * w
            }
            mag *= envelope(e, t: t)
            let deg: Double = e.axes == 1 ? 90 : e.axes == 2 ? 180 : e.dir
            let r = deg * .pi / 180
            return SIMD2(-sin(r), cos(r)) * mag
        }
    }

    private func envelope(_ e: Effect, t: Double) -> Double {
        var k = 1.0
        if e.attackTime > 0 && t < e.attackTime { k = e.attack + (1 - e.attack) * t / e.attackTime }
        if let d = e.duration, e.fadeTime > 0, t > d - e.fadeTime { k = min(k, e.fade + (1 - e.fade) * (d - t) / e.fadeTime) }
        return k
    }
}
