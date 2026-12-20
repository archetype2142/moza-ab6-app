// The value types the screens use (moved from the Swift-only model and device files when trim-core took over their
// logic). CoreBridge converts between these and trim-core's (module TrimCore).

import Foundation
import SwiftUI

/// One reading of the stick, as the base reports it.
struct StickState: Equatable, Sendable {
    /// X, Y, Z, Rx, Ry, Rz, Slider, Dial: 0…65535, 32767 is centre for a centred axis.
    var axes = [UInt16](repeating: 0, count: 8)
    /// 0…7 clockwise from up; nil when centred.
    var hat: Int?
    /// 128 buttons, bit n = button n+1.
    var buttons: (UInt64, UInt64) = (0, 0)

    func isPressed(_ n: Int) -> Bool {
        n < 64 ? buttons.0 & (1 << UInt64(n)) != 0 : buttons.1 & (1 << UInt64(n - 64)) != 0
    }

    var pressed: [Int] { (0..<128).filter(isPressed) }

    /// -1…1 around centre.
    func normalized(_ axis: Int) -> Double { (Double(axes[axis]) - 32767.5) / 32767.5 }

    static func == (a: StickState, b: StickState) -> Bool {
        a.axes == b.axes && a.hat == b.hat && a.buttons == b.buttons
    }
}

enum AxisID: Int, CaseIterable, Identifiable {
    case x, y, z, rx, ry, rz, slider, dial
    var id: Int { rawValue }
    var usageName: String { ["X", "Y", "Z", "Rx", "Ry", "Rz", "Slider", "Dial"][rawValue] }
}

/// Settings the base keeps in its own memory and applies with or without any app running.
enum BaseParam: CaseIterable, Hashable {
    case overall, maxTorque, spring, damper, inertia, friction, gameGain, strengthRoll, strengthPitch,
         restRoll, restPitch, adaptiveCentering, forceGate,
         // MOZA's table, BA0/BA2: MainSet_BaseWorkMode, Steer_ShifterMode, ShiftInhale/HinderCoefficient
         workMode, shifterLayout, shiftAssist, shiftResistance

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

/// Settings that shape the stick's feel with no game running. 0…1 each.
struct FeelSettings: Codable, Equatable {
    var strength = 0.35   // device gain, the master
    var spring = 0.5      // pull to centre
    var damper = 0.15     // resists speed
    var friction = 0.05   // resists any movement
    var inertia = 0.0     // resists acceleration
    var centerX = 0.0     // -1…1, where the spring pulls to (trim)
    var centerY = 0.0
}

/// Usable travel. The AB6 gets much stiffer at about three quarters of the range its sensor reports
/// (measured 2026-12-20: Trim's motors at 0.6 torque stop at 73% forward; a hard push by hand gets through).
/// None of MOZA's documented settings causes it or moves it. So Trim measures where that wall sits in each
/// direction and treats it as full deflection: the plot, the flight demos and the stick sent to MSFS all
/// reach 100% at the wall, and pushing through it just stays at 100%.
struct TravelLimits: Codable, Equatable {
    /// Each a fraction of the sensor's half range, 0.5…1. 1 = no scaling.
    var left = 1.0, right = 1.0, forward = 1.0, back = 1.0
    var isFull: Bool { self == TravelLimits() }

}

/// Guided twist calibration on the MHG grip (J03, serial device 0x13).
///
/// Measured on this grip (2026-12-19): the twist is grip sensor 2 (StickGet_AxisRawData [50, 5, 2]). Its whole travel
/// is only about 120 raw counts (≈2160 full left, ≈2225 middle, ≈2280 full right) with ±7 of noise at rest, and it
/// tracks HID Rz with r ≈ 0.97. The mini-stick sensors 0 and 1 sit still while twisting but throw the odd one-sample
/// glitch (one read jumped 280). So a twist is recognised by sensor 2 sweeping well past its noise *and* moving with
/// Rz, never by fixed spans on every sensor.
///
/// The grip takes the twist's *centre* from where sensor 2 is when calibration starts (calibrating mid-twist left
/// rest at +53%), so calibration starts only with the grip at rest in the middle, hands off, right after the rest
/// measurement; Done is offered only once the grip is back within a few counts of that same rest point.
enum TwistCal: Equatable {
    case idle
    case resting(progress: Double)                // hands off: measuring twist at rest before anything changes
    case calibrating(min: Int, max: Int, now: Int, rest: Int)   // sensor 2 so far, and its value at rest
    case done(String)
    case failed(String)
}

/// A colour as the hardware takes it.
struct RGB: Codable, Equatable, Hashable {
    var r: UInt8, g: UInt8, b: UInt8
    var bytes: [UInt8] { [r, g, b] }
    init(r: UInt8, g: UInt8, b: UInt8) { self.r = r; self.g = g; self.b = b }
    init?(_ bytes: [UInt8]?) {
        guard let b = bytes, b.count >= 3 else { return nil }
        self.init(r: b[0], g: b[1], b: b[2])
    }
    init(_ c: Color) {
        let n = NSColor(c).usingColorSpace(.sRGB) ?? .white
        func q(_ v: CGFloat) -> UInt8 { UInt8(max(0, min(255, (v * 255).rounded()))) }
        self.init(r: q(n.redComponent), g: q(n.greenComponent), b: q(n.blueComponent))
    }
    var color: Color { Color(.sRGB, red: Double(r) / 255, green: Double(g) / 255, blue: Double(b) / 255) }
}

/// One of the grip's two lights: 0 the status light on top, 1 the lit TGL button.
struct GripLight: Equatable {
    var color = RGB(r: 255, g: 255, b: 255)
    var brightness = 15        // 0–15
    var effect = 1             // 0 off, 1 steady, 2 breathing, 3 strobe
    var source = 0             // 0 manual (Trim), 1 telemetry (games), 2 device
}

/// Where each AB6 button's two LEDs are. Mapped on the user's AB6 (2026-12-19): strip 1 runs from button 4 to
/// button 1, strip 2 from button 8 to button 5, two LEDs per button.
enum BaseKeyLEDs {
    static func leds(button n: Int) -> (strip: Int, leds: [Int]) {
        let strip = n <= 4 ? 1 : 2
        let pair = n <= 4 ? 4 - n : 8 - n
        return (strip, [pair * 2 + 1, pair * 2 + 2])
    }
}

/// What a base button's light does on a press: light up while held, or switch colour each press.
struct KeyPressLight: Codable, Equatable {
    enum Mode: String, Codable, CaseIterable { case held, toggle }
    var mode: Mode
    var color: RGB
}

/// The AB6's own row effects, as MOZA's command table lists them for the BA2.
enum RowEffect: Int, CaseIterable, Identifiable {
    case steady = 4, breathing = 1, dynamicBreathing = 2, blinking = 0, flowing = 3, off = 5
    var id: Int { rawValue }
    var name: String {
        switch self {
        case .steady: "Steady"
        case .breathing: "Breathing"
        case .dynamicBreathing: "Pulse"
        case .blinking: "Blinking"
        case .flowing: "Flowing"
        case .off: "Off"
        }
    }
}

