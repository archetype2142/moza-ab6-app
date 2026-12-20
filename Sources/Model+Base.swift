// The base's own settings, read and written over its serial port off the main thread.

import Foundation

extension AppModel {
    /// Retries for ~30 s: right after power-on the base shows up on USB while it's still measuring its travel, and its
    /// settings port doesn't answer until that's done.
    func openBase(attempt: Int = 0) {
        DispatchQueue.global(qos: .userInitiated).async { [serial] in
            guard serial.open() else {
                DispatchQueue.main.async {
                    self.serialReady = false
                    guard self.connected else { return }
                    if attempt < 15 {
                        self.baseError = "Waiting for the base's settings port…"
                        DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
                            if self.connected && !self.serialReady { self.openBase(attempt: attempt + 1) }
                        }
                    } else {
                        self.baseError = "Couldn't reach the base's settings port."
                    }
                }
                return
            }
            var values: [BaseParam: Int] = [:]
            for p in BaseParam.allCases { if let v = serial.get(p) { values[p] = v } }
            let info = serial.info()
            let travel = Self.readTravelSettings(serial)
            DispatchQueue.main.async {
                self.travelSettings = travel
                self.base = values
                self.baseInfo = info
                self.serialReady = !values.isEmpty
                self.baseError = values.isEmpty ? "The base didn't answer." : nil
                self.rememberOriginal(values)
                if !values.isEmpty { self.readLights() }
                // the old trim pad wrote MOZA's "initial position compensation" (AD 00/01), which isn't a
                // trim; put it back to its default of 100 if it was moved
                for p in [BaseParam.restRoll, .restPitch] where (values[p] ?? 100) != 100 { self.setBase(p, 100) }
                self.infoTimer?.invalidate()
                self.infoTimer = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { _ in
                    MainActor.assumeIsolated { self.refreshInfo() }
                }
            }
        }
    }

    func closeBase() {
        infoTimer?.invalidate(); infoTimer = nil
        serialReady = false
        DispatchQueue.global().async { [serial] in serial.close() }
    }

    /// Reads (never writes) the settings that shape the stick's travel, all GETs from MOZA's command table:
    /// spring force curve [225 16 axis k], travel deadband [151|152 k], HID curve bounds [15 axis 33|34],
    /// spring centre [225 19].
    nonisolated static func readTravelSettings(_ serial: MozaSerial) -> String {
        func show(_ cmd: [UInt8]) -> String { serial.read(cmd).map { $0.map(String.init).joined(separator: " ") } ?? "no reply" }
        var out: [String] = []
        for (axis, name) in [(UInt8(0), "roll+"), (16, "roll-"), (1, "pitch+"), (17, "pitch-")] {
            out.append("spring curve \(name): deadzone \(show([225, 16, axis, 0]))  input bound \(show([225, 16, axis, 1]))  output bound \(show([225, 16, axis, 2]))")
        }
        for (cmd, name) in [(UInt8(151), "roll"), (152, "pitch")] {
            out.append("travel deadband \(name): centre \(show([cmd, 1]))  border \(show([cmd, 2]))")
        }
        for (axis, name) in [(UInt8(0), "X"), (1, "Y")] {
            out.append("HID curve \(name): input bound \(show([15, axis, 33]))  output bound \(show([15, axis, 34]))")
        }
        out.append("spring centre: \(show([225, 19]))")
        return out.joined(separator: "\n")
    }

    /// ~/Library/Logs/Trim/base-travel.txt: the travel settings plus how far each stick axis has gone this session.
    private func writeTravelLog() {
        var lines = ["\(Date())", travelSettings, ""]
        for (i, name) in [(0, "roll"), (1, "pitch")] {
            guard let r = axisRange[i] else { continue }
            let lo = (Double(r.lowerBound) - 32767.5) / 32767.5, hi = (Double(r.upperBound) - 32767.5) / 32767.5
            lines.append(String(format: "%@ reached %.3f … %.3f (raw %d … %d)", name, lo, hi, Int(r.lowerBound), Int(r.upperBound)))
        }
        let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/Trim")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? lines.joined(separator: "\n").write(to: dir.appendingPathComponent("base-travel.txt"), atomically: true, encoding: .utf8)
    }

    private func refreshInfo() {
        guard serialReady else { return }
        writeTravelLog()
        DispatchQueue.global(qos: .utility).async { [serial] in
            let i = serial.info()
            DispatchQueue.main.async { if !i.firmware.isEmpty { self.baseInfo = i } }
        }
    }

    /// Shows the new value at once; writes it ~120 ms after the last change, then reads it back.
    func setBase(_ p: BaseParam, _ value: Int) {
        base[p] = value
        pendingWrites[p]?.cancel()
        let item = DispatchWorkItem { [serial] in
            let ok = serial.set(p, value)
            DispatchQueue.main.async {
                if !ok { self.baseError = "The base didn't take that change. Try again." } else { self.baseError = nil }
            }
        }
        pendingWrites[p] = item
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + 0.12, execute: item)
    }

    func restoreBase() {
        for (p, v) in baseOriginal where base[p] != v && ![.forceGate, .workMode, .shifterLayout].contains(p) { setBase(p, v) }
    }

    /// The base's own output gate: closed, the motors make no force at all and the stick goes loose.
    var forceHalted: Bool { base[.forceGate] == 1 }

    /// The emergency stop: stops Trim's effects and closes the gate at once (no debounce).
    func haltForce() {
        stopForce()
        base[.forceGate] = 1
        pendingWrites[.forceGate]?.cancel()
        DispatchQueue.global(qos: .userInteractive).async { [serial] in
            let ok = serial.set(.forceGate, 1)
            DispatchQueue.main.async { if !ok { self.baseError = "The base didn't confirm the stop. Switch it off if it keeps pushing." } }
        }
    }

    func resumeForce() { setBase(.forceGate, 0) }

    /// Runs the base's motor calibration and follows its progress. About a minute; the stick moves itself.
    func calibrateMotor() {
        guard serialReady, calibrationProgress == nil else { return }
        stopForce()
        calibrationProgress = 0
        calibrationNote = nil
        let started = Date()
        DispatchQueue.global(qos: .userInitiated).async { [serial] in
            serial.startMotorCalibration()
            var last = 0, misses = 0
            while Date().timeIntervalSince(started) < 120 {
                Thread.sleep(forTimeInterval: 0.5)
                guard let p = serial.motorCalibrationProgress() else { misses += 1; if misses > 10 { break }; continue }
                misses = 0
                last = p
                DispatchQueue.main.async { self.calibrationProgress = min(100, p) }
                if p >= 100 { break }
            }
            let secs = Int(Date().timeIntervalSince(started))
            DispatchQueue.main.async {
                self.calibrationProgress = nil
                self.calibrationNote = last >= 100 ? "Motor calibrated in \(secs) s." :
                    (last == 0 ? "The base didn't start calibrating. Nothing changed." : "Calibration stopped at \(last)%. Run it again with the stick free.")
            }
        }
    }

    var baseChanged: Bool { baseOriginal.contains { $0.key != .forceGate && base[$0.key] != $0.value } }

    private func rememberOriginal(_ values: [BaseParam: Int]) {
        let key = "trim.baseOriginal"
        if let d = UserDefaults.standard.dictionary(forKey: key) as? [String: Int], !d.isEmpty {
            var o: [BaseParam: Int] = [:]
            for p in BaseParam.allCases { if let v = d["\(p)"] { o[p] = v } }
            baseOriginal = o
        } else {
            baseOriginal = values
            UserDefaults.standard.set(Dictionary(uniqueKeysWithValues: values.map { ("\($0.key)", $0.value) }), forKey: key)
        }
    }
}
