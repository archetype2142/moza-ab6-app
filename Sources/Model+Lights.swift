import Foundation
import SwiftUI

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

extension AppModel {
    /// Reads every light on the base and grip. Called when the settings port opens.
    func readLights() {
        DispatchQueue.global(qos: .userInitiated).async { [serial] in
            var keys: [RGB?] = []
            for n in 1...8 {
                let m = BaseKeyLEDs.leds(button: n)
                keys.append(RGB(serial.baseLed(strip: m.strip, led: m.leds[0])))
            }
            let effects = [1, 2].map { s in serial.baseRow(105, strip: s).flatMap(RowEffect.init(rawValue:)) }
            let brightness = [1, 2].map { s in serial.baseRow(103, strip: s) }
            var grip: [GripLight?] = []
            for part: UInt8 in [0, 1] {
                guard let c = RGB(serial.gripLight(99, part: part)) else { grip.append(nil); continue }
                var l = GripLight(color: c)
                if let v = serial.gripLight(98, part: part)?.first { l.brightness = Int(v) }
                if let v = serial.gripLight(100, part: part)?.first { l.effect = Int(v) }
                if let v = serial.gripLight(101, part: part)?.first { l.source = Int(v) }
                grip.append(l)
            }
            DispatchQueue.main.async {
                self.keyColors = keys
                self.rowEffects = effects
                self.rowBrightness = brightness
                self.gripLights = grip
                self.lightsReady = keys.contains { $0 != nil } || grip.contains { $0 != nil }
            }
        }
    }

    func setKeyColor(_ n: Int, _ c: RGB) {
        keyColors[n - 1] = c
        keyToggled.remove(n)
        debounceLight("key\(n)") { [serial] in
            let m = BaseKeyLEDs.leds(button: n)
            return m.leds.allSatisfy { serial.setBaseLed(strip: m.strip, led: $0, c.bytes) }
        }
    }

    func setAllKeys(_ c: RGB) {
        for n in 1...8 { keyColors[n - 1] = c }
        keyToggled.removeAll()
        debounceLight("keys") { [serial] in
            serial.setBaseLed(strip: 1, led: 0, c.bytes)
            serial.setBaseLed(strip: 2, led: 0, c.bytes)
            return serial.baseLed(strip: 1, led: 1) == c.bytes && serial.baseLed(strip: 2, led: 1) == c.bytes
        }
    }

    func setRowEffect(_ row: Int, _ e: RowEffect) {
        if rowsLinked { setBothRows(e); return }
        rowEffects[row] = e
        debounceLight("rowfx\(row)") { [serial] in
            // flowing needs the flowing style; everything else changes brightness
            serial.setBaseRow(104, strip: row + 1, e == .flowing ? 0 : 1) && serial.setBaseRow(105, strip: row + 1, e.rawValue)
        }
    }

    /// One command for both rows, so breathing, blinking and flowing run in step.
    private func setBothRows(_ e: RowEffect) {
        rowEffects = [e, e]
        debounceLight("rowfx") { [serial] in
            serial.setBaseRows(104, e == .flowing ? 0 : 1) && serial.setBaseRows(105, e.rawValue)
        }
    }

    func setRowsLinked(_ on: Bool) {
        rowsLinked = on
        guard on else { return }
        // bring row 2 in line with row 1, and restart both together
        setBothRows(rowEffects[0] ?? .steady)
        if let b = rowBrightness[0] { setRowBrightness(0, b) }
    }

    func setRowBrightness(_ row: Int, _ v: Int) {
        if rowsLinked {
            rowBrightness = [v, v]
            debounceLight("rowbr") { [serial] in serial.setBaseRows(103, v) }
            return
        }
        rowBrightness[row] = v
        debounceLight("rowbr\(row)") { [serial] in serial.setBaseRow(103, strip: row + 1, v) }
    }

    /// The base button (1–8) a HID button is, from the teach pass.
    private func baseButton(hid: Int) -> Int? {
        inputMap.first(where: { $0.value == hid && $0.key.hasPrefix("base") }).flatMap { Int($0.key.dropFirst(4)) }
    }

    /// Light while held, or switch colour on each press. Per-button colour is only reachable through the base's
    /// colour command, so each change is one write per LED; fast changes to the same button are merged.
    func keyLightPressed(hid: Int) {
        guard lightsReady, let n = baseButton(hid: hid), let l = keyPressLights[n], let normal = keyColors[n - 1] else { return }
        switch l.mode {
        case .held: writeKey(n, l.color)
        case .toggle:
            if keyToggled.contains(n) { keyToggled.remove(n) } else { keyToggled.insert(n) }
            writeKey(n, keyToggled.contains(n) ? l.color : normal)
        }
    }

    func keyLightReleased(hid: Int) {
        guard lightsReady, let n = baseButton(hid: hid), let l = keyPressLights[n], l.mode == .held, let normal = keyColors[n - 1] else { return }
        writeKey(n, normal)
    }

    private func writeKey(_ n: Int, _ c: RGB) {
        debounceLight("press\(n)", delay: 0.005) { [serial] in
            let m = BaseKeyLEDs.leds(button: n)
            for led in m.leds { serial.sendBaseLed(strip: m.strip, led: led, c.bytes) }
            return true
        }
    }

    /// The sim's autopilot on a base button: green while it's engaged, the button's own colour otherwise.
    func simAutopilotLight(_ n: Int, on: Bool) {
        guard lightsReady, (1...8).contains(n), let normal = keyColors[n - 1] else { return }
        writeKey(n, on ? RGB(r: 40, g: 255, b: 70) : normal)
    }

    func setPressLight(_ n: Int, _ l: KeyPressLight?) {
        keyPressLights[n] = l
        if l?.mode != .toggle, keyToggled.remove(n) != nil, let normal = keyColors[n - 1] { writeKey(n, normal) }
    }

    /// One setting for all eight base buttons. A nil mode turns press lights off everywhere.
    func setAllPressLights(mode: KeyPressLight.Mode?, color: RGB) {
        for n in 1...8 { setPressLight(n, mode.map { KeyPressLight(mode: $0, color: color) }) }
    }

    func setGrip(_ part: Int, _ l: GripLight) {
        guard part < gripLights.count, let old = gripLights[part] else { return }
        gripLights[part] = l
        let p = UInt8(part)
        debounceLight("grip\(part)") { [serial] in
            var ok = true
            if l.color != old.color { ok = serial.setGripLight(99, part: p, l.color.bytes) && ok }
            if l.brightness != old.brightness { ok = serial.setGripLight(98, part: p, [UInt8(l.brightness)]) && ok }
            if l.effect != old.effect { ok = serial.setGripLight(100, part: p, [UInt8(l.effect)]) && ok }
            if l.source != old.source { ok = serial.setGripLight(101, part: p, [UInt8(l.source)]) && ok }
            return ok
        }
    }

    /// Coalesces fast changes (a colour wheel drag) into one write per target, off the main thread.
    private func debounceLight(_ key: String, delay: Double = 0.08, _ work: @escaping @Sendable () -> Bool) {
        pendingLightWrites[key]?.cancel()
        let item = DispatchWorkItem {
            let ok = work()
            DispatchQueue.main.async { if !ok { self.lightNote = "The stick didn't confirm that change. Try again." } else { self.lightNote = nil } }
        }
        pendingLightWrites[key] = item
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + delay, execute: item)
    }
}
