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

    init() {
        fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = StickLink.port.bigEndian
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
    }

    /// Every input sample: sent when something changed, and every 100 ms anyway (the channel drops packets, so a
    /// lost release never sticks). `centreXY`: pitch and roll go as centred (the autopilot is moving the stick).
    func send(_ s: StickState, now: Double, centreXY: Bool) {
        var axes = s.axes.map { UInt32($0) }
        if centreXY { axes[0] = 32768; axes[1] = 32768 }
        let b = [UInt32(truncatingIfNeeded: s.buttons.0), UInt32(truncatingIfNeeded: s.buttons.0 >> 32),
                 UInt32(truncatingIfNeeded: s.buttons.1), UInt32(truncatingIfNeeded: s.buttons.1 >> 32)]
        let hat = UInt32(bitPattern: Int32(s.hat ?? -1))
        let key = axes + b + [hat]
        guard key != last || now - lastAt >= 0.1 else { return }
        last = key
        lastAt = now
        let a = axes.map(String.init).joined(separator: ",")
        let bs = b.map(String.init).joined(separator: ",")
        write("{\"t\":\"j\",\"a\":[\(a)],\"b\":[\(bs)],\"h\":\(s.hat ?? -1)}")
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
