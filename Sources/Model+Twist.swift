import Foundation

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

/// How steady twist (HID Rz) is with nobody touching the grip.
struct TwistRest: Equatable {
    var mean: Double        // HID counts; 32767.5 is the middle
    var sd: Double          // standard deviation, HID counts (full travel 65535)
    var jumps: Int          // sample-to-sample changes over 300 counts
    var seconds: Double
    var rawMid: Int         // median of grip sensor 2 at rest
    var rawSpread: Int      // its max - min at rest
    var maxDev: Double      // furthest it strayed from the middle, as a fraction of half travel (what Live shows as %)

    var text: String { String(format: "reads %+.1f%%, sd %.0f, %d jumps", (mean - 32767.5) / 327.675, sd, jumps) }
}

@MainActor private var twistBefore: TwistRest?

/// Trim's own twist deadzone, a fraction of half travel. Each calibration sizes it from the wobble it measures with
/// nobody touching the grip (the twist sensor's own noise, which calibration can't remove).
@MainActor var twistDeadzone: Double = UserDefaults.standard.double(forKey: "twistDeadzone")

extension AppModel {
    nonisolated private static let twistAxis: UInt8 = 2
    /// Sensor 2 must sweep at least this far (≈ half its travel, ~8× its rest noise) and correlate with Rz this well.
    /// Done needs at least this much of sensor 2's ~120-count travel, with the grip back within `centreTolerance` of rest.
    nonisolated static let twistMinSweep = 60
    nonisolated static let centreTolerance = 12
    /// At rest sensor 2 wanders ±7; more than this means a hand is on the grip.
    nonisolated private static let restMaxSpread = 25
    nonisolated private static let restSeconds = 5.0

    /// Measures twist at rest for `seconds`, sampling HID Rz at ~200 Hz and grip sensor 2 alongside for the log.
    nonisolated private static func measureRest(stick: HIDStick, serial: MozaSerial, seconds: Double, tag: String,
                                                progress: (Double) -> Bool) -> TwistRest? {
        var rz: [Double] = [], raws: [Int] = [], log = "t,hidRz,raw2\n"
        let t0 = Date()
        var i = 0
        while Date().timeIntervalSince(t0) < seconds {
            let v = Double(stick.state.axes[5])
            rz.append(v)
            var raw = ""
            if i % 8 == 0, let r = serial.gripAxisRaw(twistAxis) { raw = String(r); raws.append(r) }
            log += String(format: "%.3f,%.0f,", Date().timeIntervalSince(t0), v) + raw + "\n"
            if i % 20 == 0, !progress(Date().timeIntervalSince(t0) / seconds) { return nil }
            i += 1
            Thread.sleep(forTimeInterval: 0.005)
        }
        writeLog("twist-rest-\(tag)", log)
        let mean = rz.reduce(0, +) / Double(rz.count)
        let sd = (rz.map { ($0 - mean) * ($0 - mean) }.reduce(0, +) / Double(rz.count)).squareRoot()
        let jumps = zip(rz, rz.dropFirst()).filter { abs($0 - $1) > 300 }.count
        let sorted = raws.sorted()
        let maxDev = rz.map { abs($0 - 32767.5) / 32767.5 }.max() ?? 0
        return TwistRest(mean: mean, sd: sd, jumps: jumps, seconds: seconds, rawMid: sorted.isEmpty ? -1 : sorted[sorted.count / 2],
                         rawSpread: sorted.isEmpty ? 0 : sorted.last! - sorted.first!, maxDev: maxDev)
    }

    /// Twist with the deadzone taken out, rescaled so a full twist still reaches the ends.
    nonisolated static func shapeTwist(_ v: UInt16, deadzone dz: Double) -> UInt16 {
        guard dz > 0, dz < 1 else { return v }
        let x = (Double(v) - 32767.5) / 32767.5
        let m = Swift.min(1, abs(x))
        let y = m <= dz ? 0 : (m - dz) / (1 - dz) * (x < 0 ? -1 : 1)
        return UInt16(Swift.max(0, Swift.min(65535, (y * 32767.5 + 32767.5).rounded())))
    }

    /// The deadzone that hides this much wobble at rest: 10% over the furthest stray, in 0.5% steps, 1–10%.
    nonisolated static func deadzone(for rest: TwistRest) -> Double {
        Swift.min(0.10, Swift.max(0.01, (rest.maxDev * 1.1 * 200).rounded(.up) / 200))
    }

    nonisolated private static func writeLog(_ name: String, _ text: String) {
        let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/Trim")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? text.write(to: dir.appendingPathComponent("\(name)-\(Int(Date().timeIntervalSince1970)).csv"),
                        atomically: true, encoding: .utf8)
    }

    /// Step 1: hands off for a few seconds to measure twist at rest; with the grip still and centred, start calibrating.
    func startTwistCal() {
        guard serialReady else { return }
        if case .resting = twistCal { return }
        if case .calibrating = twistCal { return }
        twistCal = .resting(progress: 0)
        twistBefore = nil
        DispatchQueue.global(qos: .userInitiated).async { [serial, stick] in
            let before = Self.measureRest(stick: stick, serial: serial, seconds: Self.restSeconds, tag: "before") { p in
                DispatchQueue.main.sync {
                    guard case .resting = self.twistCal else { return false }
                    self.twistCal = .resting(progress: p)
                    return true
                }
            }
            guard let before else { return }
            // the grip must be still and in the middle: it takes its centre from here
            guard before.rawMid > 0, before.rawSpread <= Self.restMaxSpread else {
                DispatchQueue.main.async {
                    guard case .resting = self.twistCal else { return }
                    self.twistCal = .failed(before.rawMid > 0
                        ? "The grip moved while Trim was measuring it at rest (by \(before.rawSpread)). Nothing was changed. Let go of it completely and try again."
                        : "The grip didn't answer. Nothing was changed.")
                }
                return
            }
            let go = DispatchQueue.main.sync { () -> Bool in
                guard case .resting = self.twistCal else { return false }
                twistBefore = before
                return true
            }
            guard go else { return }
            serial.gripCalibrate(axis: Self.twistAxis, start: true)
            DispatchQueue.main.async {
                guard case .resting = self.twistCal else {
                    DispatchQueue.global().async { serial.gripCalibrate(axis: Self.twistAxis, start: false) }
                    return
                }
                self.twistCal = .calibrating(min: before.rawMid, max: before.rawMid, now: before.rawMid, rest: before.rawMid)
                self.followTwistCal()
            }
        }
    }

    private func followTwistCal() {
        DispatchQueue.global(qos: .userInitiated).async { [serial] in
            while true {
                let v = serial.gripAxisRaw(Self.twistAxis)
                let go = DispatchQueue.main.sync { () -> Bool in
                    guard case let .calibrating(lo, hi, now, rest) = self.twistCal else { return false }
                    let x = v ?? now
                    self.twistCal = .calibrating(min: min(lo, x), max: max(hi, x), now: x, rest: rest)
                    return true
                }
                if !go { return }
                Thread.sleep(forTimeInterval: 0.05)
            }
        }
    }

    /// The pilot has let the grip settle in the middle and let go: end calibration, then measure twist at rest again.
    func finishTwistCal() {
        guard case let .calibrating(lo, hi, _, _) = twistCal else { return }
        let range = hi >= lo ? hi - lo : 0
        twistCal = .done("Saving… keep your hands off the grip.")
        let before = twistBefore
        DispatchQueue.global(qos: .userInitiated).async { [serial, stick] in
            serial.gripCalibrate(axis: Self.twistAxis, start: false)
            Thread.sleep(forTimeInterval: 0.8)
            let after = Self.measureRest(stick: stick, serial: serial, seconds: Self.restSeconds, tag: "after") { _ in true }
            DispatchQueue.main.async {
                var text = "Calibrated over a twist range of \(range)."
                if let before, let after {
                    text += "\nTwist at rest, before: \(before.text). After: \(after.text)."
                    text += after.sd < before.sd * 0.8 ? " Steadier." : after.sd > before.sd * 1.2 ? " Not steadier: the sensor itself is noisy." : " About the same."
                    if abs(after.mean - 32767.5) > 3277 {
                        text += "\nTwist doesn't rest in the middle yet: run it again, hands off until it asks you to twist."
                    } else {
                        let dz = Self.deadzone(for: after)
                        twistDeadzone = dz
                        UserDefaults.standard.set(dz, forKey: "twistDeadzone")
                        text += String(format: "\nAt rest it still wobbles up to ±%.1f%%, so Trim now ignores twist within ±%.1f%% of the middle.", after.maxDev * 100, dz * 100)
                    }
                }
                self.twistCal = .done(text)
            }
        }
    }

    /// Cancel mid-way: stop the grip's calibration if it started, so it keeps what it had.
    func cancelTwistCal() {
        let started: Bool = { if case .calibrating = twistCal { return true } else { return false } }()
        twistCal = .idle
        if started { DispatchQueue.global().async { [serial] in serial.gripCalibrate(axis: Self.twistAxis, start: false) } }
    }
}
