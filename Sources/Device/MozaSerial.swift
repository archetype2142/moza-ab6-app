// MOZA's own settings protocol over the base's USB serial port (CDC-ACM, /dev/cu.usbmodem*).
// Frame: 7E N group device cmd… value… checksum, N = len(cmd + value), checksum = (0x0D + sum of every
// byte before it, 7E included) & 0xFF, values big-endian, a 0x7E inside a frame is sent twice.
// The flight base is device 0x12: GET is group 0x1E, SET is 0x1F; replies come from 0x21 with group|0x80.
// Only documented commands are sent (see docs/moza-protocol.md). Never send group 0x20 subcommand 15.

import Foundation

/// Settings the base keeps in its own memory and applies with or without any app running.
enum BaseParam: CaseIterable, Hashable {
    case overall, maxTorque, spring, damper, inertia, friction, gameGain, strengthRoll, strengthPitch,
         restRoll, restPitch, adaptiveCentering, forceGate,
         // MOZA's table, BA0/BA2: MainSet_BaseWorkMode, Steer_ShifterMode, ShiftInhale/HinderCoefficient
         workMode, shifterLayout, shiftAssist, shiftResistance

    var cmd: [UInt8] {
        switch self {
        case .overall: [0xAE]
        case .maxTorque: [0xA9]
        case .spring: [0xAF]
        case .damper: [0xB0]
        case .inertia: [0xB1]
        case .friction: [0xB2]
        case .gameGain: [0x99]
        case .strengthRoll: [0xCD, 0x00]
        case .strengthPitch: [0xCD, 0x02]
        case .restRoll: [0xAD, 0x00]
        case .restPitch: [0xAD, 0x01]
        case .adaptiveCentering: [0xD0]
        case .forceGate: [0xDE]
        case .workMode: [0x5D]
        case .shifterLayout: [0xD3]
        case .shiftAssist: [0xD5]
        case .shiftResistance: [0xD6]
        }
    }
    /// Value bytes after the command.
    var width: Int {
        switch self {
        case .strengthRoll, .strengthPitch, .restRoll, .restPitch, .workMode: 1
        default: 2
        }
    }
    var range: ClosedRange<Int> {
        switch self {
        case .restRoll, .restPitch: 25...175
        case .adaptiveCentering, .forceGate, .workMode: 0...1
        case .shifterLayout: 0...9
        default: 0...100
        }
    }
}

struct BaseInfo: Equatable {
    var firmware = ""
    var mcuTemp: Double?
    var calibration: Int?   // 0 never, 1 running, 2 done, 3 failed
}

final class MozaSerial: @unchecked Sendable {
    private let queue = DispatchQueue(label: "Trim serial", qos: .userInitiated)
    private var fd: Int32 = -1
    private var readSource: DispatchSourceRead?
    private var parser = FrameParser()
    private var waiters: [(match: ([UInt8]) -> Bool, done: ([UInt8]) -> Void)] = []
    private let lock = NSLock()

    var isOpen: Bool { queue.sync { fd >= 0 } }

    /// Opens the first /dev/cu.usbmodem* that answers like a MOZA base.
    func open() -> Bool {
        queue.sync {
            if fd >= 0 { return true }
            let ports = (try? FileManager.default.contentsOfDirectory(atPath: "/dev"))?
                .filter { $0.hasPrefix("cu.usbmodem") }.sorted() ?? []
            for p in ports {
                let f = Darwin.open("/dev/" + p, O_RDWR | O_NOCTTY | O_NONBLOCK)
                guard f >= 0 else { continue }
                var t = termios()
                tcgetattr(f, &t)
                cfmakeraw(&t)
                t.c_cflag |= tcflag_t(CLOCAL | CREAD)
                cfsetspeed(&t, speed_t(B115200))
                tcsetattr(f, TCSANOW, &t)
                fd = f
                startReading()
                if requestSync(group: 0x04, cmd: [], timeout: 0.4) != nil { return true }
                closeLocked()
            }
            return false
        }
    }

    func close() { queue.sync { closeLocked() } }

    private func closeLocked() {
        readSource?.cancel(); readSource = nil
        if fd >= 0 { Darwin.close(fd); fd = -1 }
        lock.withLock { waiters.removeAll() }
    }

    // MARK: - reads and writes (call off the main thread)

    func get(_ p: BaseParam) -> Int? {
        queue.sync {
            guard let r = requestSync(group: 0x1E, cmd: p.cmd, timeout: 0.3) else { return nil }
            let v = Array(r.dropFirst(p.cmd.count))
            guard v.count >= p.width else { return nil }
            return v.prefix(p.width).reduce(0) { $0 << 8 | Int($1) }
        }
    }

    /// A GET from MOZA's own command table (group 0x1E), for read-only diagnostics. Returns the value bytes.
    func read(_ cmd: [UInt8]) -> [UInt8]? {
        queue.sync { requestSync(group: 0x1E, cmd: cmd, timeout: 0.3).map { Array($0.dropFirst(cmd.count)) } }
    }

    /// Writes and reads back. True when the base now holds `value`.
    @discardableResult
    func set(_ p: BaseParam, _ value: Int) -> Bool {
        let v = min(p.range.upperBound, max(p.range.lowerBound, value))
        let bytes: [UInt8] = p.width == 1 ? [UInt8(v)] : [UInt8(v >> 8), UInt8(v & 0xFF)]
        queue.sync { write(group: 0x1F, payload: p.cmd + bytes) }
        // the SET ack carries no value and is sometimes lost: the read-back is the confirmation
        return get(p) == v
    }

    /// Motor (cogging torque) calibration. Start frame captured from MOZA Cockpit on an AB9
    /// (sjensen/ed-moza-ffb, 2026-08-28): SET 0xC2 = 0x0000; GET 0xC2 then climbs 0 → 100 over ~53 s while
    /// the motors sweep the stick. The stick must be free.
    func startMotorCalibration() {
        queue.sync { write(group: 0x1F, payload: [0xC2, 0x00, 0x00]) }
    }

    func motorCalibrationProgress() -> Int? {
        queue.sync {
            guard let r = requestSync(group: 0x1E, cmd: [0xC2], timeout: 0.3), r.count >= 3 else { return nil }
            return Int(r[1]) << 8 | Int(r[2])
        }
    }

    func info() -> BaseInfo {
        queue.sync {
            var i = BaseInfo()
            if let fw = requestSync(group: 0x04, cmd: [], timeout: 0.3), fw.count >= 4 {
                i.firmware = fw.prefix(4).map(String.init).joined(separator: ".")
            }
            if let t = requestSync(group: 0x2B, cmd: [0x04], timeout: 0.3), t.count >= 3 {
                i.mcuTemp = Double(Int(t[1]) << 8 | Int(t[2])) / 100
            }
            if let c = requestSync(group: 0x1E, cmd: [0x82], timeout: 0.3), c.count >= 3 {
                i.calibration = Int(c[2])
            }
            return i
        }
    }

    // MARK: - framing

    private func write(group: UInt8, payload: [UInt8], device: UInt8 = 0x12) {
        guard fd >= 0 else { return }
        let body: [UInt8] = [UInt8(payload.count), group, device] + payload
        var wire: [UInt8] = [0x7E]
        for b in body { wire.append(b); if b == 0x7E { wire.append(0x7E) } }
        let chk = UInt8((0x0D + wire.reduce(0) { $0 + Int($1) }) & 0xFF)
        wire.append(chk); if chk == 0x7E { wire.append(0x7E) }
        _ = wire.withUnsafeBufferPointer { Darwin.write(fd, $0.baseAddress, $0.count) }
    }

    /// Sends a request and waits for the reply whose group and command match. Runs on `queue`; replies are
    /// parsed on a separate reader queue so waiting here doesn't block them.
    private func requestSync(group: UInt8, cmd: [UInt8], timeout: TimeInterval, device: UInt8 = 0x12, extra: [UInt8] = []) -> [UInt8]? {
        let sem = DispatchSemaphore(value: 0)
        var result: [UInt8]?
        let want = group | 0x80
        lock.withLock {
            waiters.append((match: { f in f.count >= 2 && f[0] == want && Array(f.dropFirst(2).prefix(cmd.count)) == cmd },
                            done: { f in result = Array(f.dropFirst(2)); sem.signal() }))
        }
        write(group: group, payload: cmd + extra, device: device)
        if sem.wait(timeout: .now() + timeout) == .timedOut {
            lock.withLock { if !waiters.isEmpty { waiters.removeLast() } }
            return nil
        }
        return result
    }

    // MARK: - lights (commands from MOZA's SDK command table, MOZA_SDK 1.0.0.6)

    /// AB6 (BA2) button lights: two strips of 8 LEDs, two LEDs per button. GET 0x1E [102, strip, led] → [.., r, g, b];
    /// SET 0x1F [102, strip, led, r, g, b]. led 0 = the whole strip.
    func baseLed(strip: Int, led: Int) -> [UInt8]? {
        queue.sync {
            let cmd: [UInt8] = [102, UInt8(strip), UInt8(led)]
            guard let r = requestSync(group: 0x1E, cmd: cmd, timeout: 0.3), r.count >= 6 else { return nil }
            return Array(r[3..<6])
        }
    }

    /// Fire-and-forget colour change for press lights: no read-back, so a press shows within a frame.
    func sendBaseLed(strip: Int, led: Int, _ rgb: [UInt8]) {
        queue.sync { write(group: 0x1F, payload: [102, UInt8(strip), UInt8(led)] + rgb) }
    }

    @discardableResult
    func setBaseLed(strip: Int, led: Int, _ rgb: [UInt8]) -> Bool {
        queue.sync { write(group: 0x1F, payload: [102, UInt8(strip), UInt8(led)] + rgb) }
        return led == 0 || baseLed(strip: strip, led: led) == rgb
    }

    /// A row of AB6 buttons (strip 1 = buttons 1–4, 2 = 5–8): GET/SET [cmd, strip, value]. 103 brightness 0–15,
    /// 104 effect style (0 flowing, 1 brightness), 105 effect (0 blink, 1 breathe, 2 dynamic breathe, 3 flowing, 4 steady, 5 off).
    func baseRow(_ cmd: UInt8, strip: Int) -> Int? {
        queue.sync {
            guard let r = requestSync(group: 0x1E, cmd: [cmd, UInt8(strip)], timeout: 0.3), r.count >= 3 else { return nil }
            return Int(r[2])
        }
    }

    /// Both rows in one command (MOZA's "_ALL", strip 0), so their effects start together; read back per strip.
    @discardableResult
    func setBaseRows(_ cmd: UInt8, _ v: Int) -> Bool {
        queue.sync { write(group: 0x1F, payload: [cmd, 0, UInt8(v)]) }
        return baseRow(cmd, strip: 1) == v && baseRow(cmd, strip: 2) == v
    }

    @discardableResult
    func setBaseRow(_ cmd: UInt8, strip: Int, _ v: Int) -> Bool {
        queue.sync { write(group: 0x1F, payload: [cmd, UInt8(strip), UInt8(v)]) }
        return baseRow(cmd, strip: strip) == v
    }

    /// MHG (J03) grip lights on device 0x13: GET group 50 / SET group 51, [cmd, part] where part 0 is the status light
    /// on top and 1 the lit button. cmd 98 brightness 0–15, 99 colour r g b, 100 effect (0 off, 1 steady, 2 breathing,
    /// 3 strobe), 101 who drives it (0 manual, 1 telemetry, 2 device).
    func gripLight(_ cmd: UInt8, part: UInt8) -> [UInt8]? {
        queue.sync {
            let extra: [UInt8] = (cmd == 99 && part == 0) ? [0] : []
            guard let r = requestSync(group: 50, cmd: [cmd, part], timeout: 0.3, device: 0x13, extra: extra), r.count > 2 else { return nil }
            return Array(r.dropFirst(2))
        }
    }

    @discardableResult
    func setGripLight(_ cmd: UInt8, part: UInt8, _ value: [UInt8]) -> Bool {
        queue.sync { write(group: 51, payload: [cmd, part] + value, device: 0x13) }
        return gripLight(cmd, part: part) == value
    }

    /// The grip's raw sensor reading for one axis (StickGet_AxisRawData, group 50 [5, axis] on dev 0x13). On the J03,
    /// 0 and 1 are the mini stick and 2 the twist (the grip's heartbeat lists thumb_x, thumb_y, axis_z).
    func gripAxisRaw(_ axis: UInt8) -> Int? {
        queue.sync {
            guard let r = requestSync(group: 50, cmd: [5, axis], timeout: 0.2, device: 0x13), r.count >= 4 else { return nil }
            return Int(r[2]) << 8 | Int(r[3])
        }
    }

    /// StickCtrl_Axis{n}Calib, group 52 [4 + axis, 1 start | 0 stop] on dev 0x13.
    func gripCalibrate(axis: UInt8, start: Bool) {
        queue.sync { write(group: 52, payload: [4 + axis, start ? 1 : 0], device: 0x13) }
    }

    private let readQueue = DispatchQueue(label: "Trim serial read")

    private func startReading() {
        let src = DispatchSource.makeReadSource(fileDescriptor: fd, queue: readQueue)
        let f = fd
        src.setEventHandler { [weak self] in
            var buf = [UInt8](repeating: 0, count: 1024)
            let n = Darwin.read(f, &buf, 1024)
            guard n > 0, let self else { return }
            for frame in self.parser.feed(buf.prefix(n)) { self.deliver(frame) }
        }
        src.resume()
        readSource = src
    }

    /// `frame` is [group, device, payload…] without length or checksum.
    private func deliver(_ frame: [UInt8]) {
        lock.withLock {
            if let i = waiters.firstIndex(where: { $0.match(frame) }) {
                let w = waiters.remove(at: i)
                // payload after group+device, command bytes included
                w.done(frame)
            }
        }
    }
}

/// Splits the serial byte stream into frames, undoing 0x7E doubling and checking the checksum.
/// Emits [group, device, payload…].
struct FrameParser {
    private var inFrame = false
    private var pending7E = false
    private var body: [UInt8] = []
    private var need = -1
    private var sum = 0

    mutating func feed<S: Sequence>(_ bytes: S) -> [[UInt8]] where S.Element == UInt8 {
        var out: [[UInt8]] = []
        for b in bytes {
            if pending7E {
                pending7E = false
                if b == 0x7E {                       // doubled: a literal 0x7E
                    if need < 0 || body.count < need { sum += 0x7E }
                    data(0x7E, &out)
                } else {                             // the lone 7E started a new frame
                    start()
                    data(b, &out)
                }
                continue
            }
            if b == 0x7E {
                if inFrame { pending7E = true } else { start() }
                continue
            }
            data(b, &out)
        }
        return out
    }

    private mutating func start() { inFrame = true; body = []; need = -1; sum = 0x7E }

    private mutating func data(_ b: UInt8, _ out: inout [[UInt8]]) {
        guard inFrame else { return }
        if need >= 0 && body.count == need {
            if UInt8((0x0D + sum) & 0xFF) == b { out.append(Array(body.dropFirst())) }
            inFrame = false
            return
        }
        body.append(b); sum += Int(b)
        if body.count == 1 { need = Int(b) + 3 }
        if body.count > 300 { inFrame = false }
    }
}
