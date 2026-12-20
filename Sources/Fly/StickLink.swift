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
    // sees: 8 directions, "h" 0 = up then clockwise (joy_win.rs: vJoy's POV = h × 45°). Engages past 60% of its
    // travel, lets go under 40%; a held direction stays until the stick is 30° from its centre (not 22.5°), so the
    // edge between two directions doesn't flicker. Signs: up = HIGH Ry, from the PC's 20:20 labelled pass (only
    // winmm's 6th axis moved: 65535 on up, 2 on down); right = high Rx is NOT measured yet. The PC session checks vJoy
    // reads 0/9000/18000/27000 for up/right/down/left with the user; flip a constant here if one is wrong.
    static let thumbUpIsLowY = false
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
            if off <= 30 { return d }
        }
        let dir = Int((deg + 22.5) / 45) % 8
        thumbDir = dir
        return dir
    }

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
