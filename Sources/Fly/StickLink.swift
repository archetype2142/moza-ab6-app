import Foundation
import Darwin

/// Trim → PC: the stick as a joystick on the PC (vJoy, or an Xbox pad), and sim events from the MSFS page.
/// Sent to PC Viewer on 127.0.0.1:47616, which passes them to the PC's agent on the stream's fast channel
/// (remote-desk viewer/src/stream.rs → host/src/joy_win.rs, sim_win.rs). Only while PC Viewer has the PC open.
@MainActor
final class StickLink {
    static let port: UInt16 = 47616
    private var fd: Int32 = -1
    private var addr = sockaddr_in()
    private var last: [UInt32] = []
    private var lastAt = 0.0
    /// The mini stick's direction while it's acting as a hat (nil: centred), kept between samples for hysteresis.
    private var thumbDir: Int?

    // The MHG's POV mini stick is an analog thumbstick (axes 3 and 4, Rx/Ry), not a hat: DCS's and MSFS's hat
    // bindings (trim, view) never fire from it. With "Mini stick acts as a hat" on, it also drives the hat the PC
    // sees, in four directions: the PC's vJoy hat is 4-way and rounds a diagonal to the next direction clockwise,
    // so an 8-way hat would trim the wrong way. "h": 0 up, 2 right, 4 down, 6 left (joy_win.rs: POV = h × 45°).
    // Engages past 60% of its travel, lets go under 40%; a held direction stays until the stick is 55° off it (not
    // 45°), so the edge between two doesn't flicker. Signs measured on the PC at 20:24 (PC time), each direction
    // moving only its own axis: up = Thumb Y at its minimum, right = Thumb X at its maximum.
    static let thumbUpIsLowY = true
    static let thumbRightIsHighX = true

    private func thumbHat(_ axes: [UInt32]) -> Int? {
        var x = (Double(axes[3]) - 32768) / 32768, y = (Double(axes[4]) - 32768) / 32768
        if !Self.thumbRightIsHighX { x = -x }
        if Self.thumbUpIsLowY { y = -y }             // y: + up from here on
        let r = (x * x + y * y).squareRoot()
        if r < 0.4 { thumbDir = nil; return nil }
        if r < 0.6 && thumbDir == nil { return nil }
        let deg = (atan2(x, y) * 180 / .pi + 360).truncatingRemainder(dividingBy: 360)   // 0 = up, clockwise
        if let d = thumbDir {
            let off = abs((deg - Double(d) * 45 + 540).truncatingRemainder(dividingBy: 360) - 180)
            if off <= 55 { return d }
        }
        let dir = (Int((deg + 45) / 90) % 4) * 2
        thumbDir = dir
        return dir
    }

    init() {
        fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = StickLink.port.bigEndian
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
    }

    /// Every input sample: sent when something changed, and every 100 ms anyway (the channel drops packets, so a
    /// lost release never sticks). `centreXY`: pitch and roll go as centred (the autopilot is moving the stick).
    /// `thumbAsHat`: the mini stick works the hat while the base's own hat is centred.
    func send(_ s: StickState, now: Double, centreXY: Bool, thumbAsHat: Bool = false) {
        var axes = s.axes.map { UInt32($0) }
        if centreXY { axes[0] = 32768; axes[1] = 32768 }
        let b = [UInt32(truncatingIfNeeded: s.buttons.0), UInt32(truncatingIfNeeded: s.buttons.0 >> 32),
                 UInt32(truncatingIfNeeded: s.buttons.1), UInt32(truncatingIfNeeded: s.buttons.1 >> 32)]
        var h = s.hat ?? -1
        if thumbAsHat && h < 0, let t = thumbHat(axes) { h = t } else if !thumbAsHat || h >= 0 { thumbDir = nil }
        let hat = UInt32(bitPattern: Int32(h))
        let key = axes + b + [hat]
        guard key != last || now - lastAt >= 0.1 else { return }
        last = key
        lastAt = now
        let a = axes.map(String.init).joined(separator: ",")
        let bs = b.map(String.init).joined(separator: ",")
        write("{\"t\":\"j\",\"a\":[\(a)],\"b\":[\(bs)],\"h\":\(h)}")
    }

    /// A centred stick with nothing pressed (sending turned off).
    func release() {
        last = []
        write("{\"t\":\"j\",\"a\":[32768,32768,32768,32768,32768,32768,0,0],\"b\":[0,0,0,0],\"h\":-1}")
    }

    /// A sim event (the PC only accepts its own list: autopilot, gear, flaps, brakes, lights, pause).
    func event(_ name: String, _ value: Int = 0) {
        write("{\"t\":\"se\",\"e\":\"\(name)\",\"v\":\(value)}")
    }

    private func write(_ s: String) {
        guard fd >= 0 else { return }
        _ = s.withCString { p in
            withUnsafePointer(to: &addr) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    sendto(fd, p, strlen(p), 0, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
                }
            }
        }
    }
}
