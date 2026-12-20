// The Mac app on trim-core (core/, module TrimCore). The core runs the base, the sims, buttons, lights and force on
// threads of its own; this file starts it, polls `snapshot()` at display rate and turns it into AppModel's
// observable properties (so the screens work as before), and sends the screens' changes back as commands.
//
// TRIM_FAKE_BASE=1 starts the core on a fake base with no sim link and its own settings and log folders: a test copy
// never opens the real base or Trim's UDP ports.

import AppKit
import CoreGraphics
import Foundation
import TrimCore

@MainActor
final class CoreBridge {
    let core: Core
    let fake: Bool
    private var timer: Timer?
    private var configRev: UInt64 = 0
    private var simJSON: String?
    private var gamesJSON: String?
    private var efbJSON: String?
    private var nearJSON: String?
    private var airportsJSON: String?
    private var notesSeq: UInt64 = 0
    /// Where the core writes its logs, msfs-force.txt and flight recordings.
    let logDir: URL

    init() {
        let env = ProcessInfo.processInfo.environment
        fake = env["TRIM_FAKE_BASE"] == "1"
        let home = FileManager.default.homeDirectoryForCurrentUser
        let support = home.appendingPathComponent("Library/Application Support/Trim")
        let logs = home.appendingPathComponent("Library/Logs/Trim")
        logDir = fake ? logs.appendingPathComponent("fake-base") : logs
        let config = CoreConfig(
            dataDir: (fake ? support.appendingPathComponent("fake-base") : support).path,
            logDir: (fake ? logs.appendingPathComponent("fake-base") : logs).path,
            fakeBase: fake,
            link: fake ? .off : .remote,
            macDefaultsJson: Self.macDefaults(),
            windowsSettingsJson: nil,
            handedOver: false)
        core = Core(config: config, host: MacHost())
    }

    /// The Swift-only app's UserDefaults keys, for the core's one-time import (it reads them only when it has no
    /// settings.json yet). Data values go as their JSON text.
    static func macDefaults() -> String? {
        let d = UserDefaults.standard
        var out: [String: Any] = [:]
        for k in ["trim.v1", "trim.aircraftFeel", "trim.travel"] {
            if let data = d.data(forKey: k), let s = String(data: data, encoding: .utf8) { out[k] = s }
        }
        for k in ["trim.aircraft"] { if let s = d.string(forKey: k) { out[k] = s } }
        for k in ["trim.feelSim", "trim.sendStick", "trim.apMovesStick", "trim.leversToSim", "trim.reverseSlider",
                  "trim.reverseDial", "trim.flySound", "trim.thumbAsHat", "trim.followSimTrim",
                  "trim.dynPressure", "trim.travelShrink"] {
            if let v = d.object(forKey: k) as? Bool { out[k] = v }
        }
        if d.object(forKey: "trim.simAPButton") != nil { out["trim.simAPButton"] = d.integer(forKey: "trim.simAPButton") }
        if d.object(forKey: "twistDeadzone") != nil { out["twistDeadzone"] = d.double(forKey: "twistDeadzone") }
        if d.object(forKey: "trim.followSimTrimRatio") != nil {
            out["trim.followSimTrimRatio"] = d.double(forKey: "trim.followSimTrimRatio")
        }
        if let o = d.dictionary(forKey: "trim.baseOriginal") as? [String: Int] { out["trim.baseOriginal"] = o }
        guard !out.isEmpty, let data = try? JSONSerialization.data(withJSONObject: out) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    func start(_ m: AppModel) {
        apply(core.snapshot(), to: m)
        let t = Timer(timeInterval: 1.0 / 120, repeats: true) { [weak self, weak m] _ in
            MainActor.assumeIsolated {
                guard let self, let m else { return }
                self.apply(self.core.snapshot(), to: m)
            }
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    func send(_ c: Command) { core.command(c: c) }

    /// The live force graph's last 10 s and the force's sources now (the Force page reads it at 30 Hz).
    func forceTrace() -> ForceTrace { core.forceTrace() }

    /// The app is quitting (or was killed): force off and the base handed back before the process goes.
    func shutdown() {
        timer?.invalidate()
        core.shutdown()
        if defaultsWrite != nil { writeMacDefaults() }
    }

    // MARK: - settings back to UserDefaults

    private var defaultsWrite: DispatchWorkItem?

    /// A second after the settings last changed, they go back to the Swift-only app's UserDefaults keys too.
    private func scheduleDefaultsWrite() {
        guard !fake else { return }
        defaultsWrite?.cancel()
        let w = DispatchWorkItem { [weak self] in self?.writeMacDefaults() }
        defaultsWrite = w
        DispatchQueue.main.asyncAfter(deadline: .now() + 1, execute: w)
    }

    /// The core's settings, written in the shapes the Swift-only app reads (trim-core settings::export_mac), so a
    /// TRIM_CORE=0 build, or a rollback to it, starts from today's settings. Never in the fake-base test copy: it
    /// shares the installed Trim's UserDefaults.
    private func writeMacDefaults() {
        defaultsWrite = nil
        guard !fake, let data = core.macDefaults().data(using: .utf8),
              let o = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        let d = UserDefaults.standard
        for k in ["trim.v1", "trim.aircraftFeel", "trim.travel"] {
            if let s = o[k] as? String { d.set(Data(s.utf8), forKey: k) }
        }
        if let s = o["trim.aircraft"] as? String { d.set(s, forKey: "trim.aircraft") }
        for k in ["trim.feelSim", "trim.sendStick", "trim.apMovesStick", "trim.leversToSim", "trim.reverseSlider",
                  "trim.reverseDial", "trim.flySound", "trim.thumbAsHat", "trim.followSimTrim",
                  "trim.dynPressure", "trim.travelShrink"] {
            if let b = o[k] as? Bool { d.set(b, forKey: k) }
        }
        if let n = o["trim.simAPButton"] as? Int { d.set(n, forKey: "trim.simAPButton") }
        if let x = o["twistDeadzone"] as? Double { d.set(x, forKey: "twistDeadzone") }
        if let x = o["trim.followSimTrimRatio"] as? Double { d.set(x, forKey: "trim.followSimTrimRatio") }
        if let b = o["trim.baseOriginal"] as? [String: Int], !b.isEmpty { d.set(b, forKey: "trim.baseOriginal") }
    }

    // MARK: - snapshot → AppModel

    private func apply(_ s: Snapshot, to m: AppModel) {
        if s.configRev != configRev {
            configRev = s.configRev
            apply(core.config(), to: m)
            scheduleDefaultsWrite()
        }
        m.applying = true
        defer { m.applying = false }
        m.update(\.connected, s.connected)
        m.update(\.productName, s.product)
        m.update(\.reportsPerSecond, Int(s.reportsPerSec))
        m.coreNow = s.now
        var st = StickState()
        st.axes = s.stick.axes
        st.hat = s.stick.hat.map(Int.init)
        st.buttons = (s.stick.buttonsLo, s.stick.buttonsHi)
        let pressedBefore = m.state
        m.update(\.state, st)
        m.rawXY = SIMD2(s.rawX, s.rawY)
        m.update(\.axisRange, s.axisRange.map { $0.map { $0.lo...$0.hi } })
        // last presses, on the app's clock (screens compare with Date.timeIntervalSinceReferenceDate)
        let offset = Date.timeIntervalSinceReferenceDate - s.now
        var lp: [Int: TimeInterval] = [:]
        for (k, v) in s.lastPress { lp[Int(k)] = v + offset }
        if lp.count != m.lastPress.count || lp.contains(where: { abs((m.lastPress[$0.key] ?? -1) - $0.value) > 0.001 }) {
            m.lastPress = lp
        }
        m.update(\.knownButtons, s.knownButtons.map(Int.init))
        m.update(\.teachIndex, s.teachIndex.map(Int.init))
        m.update(\.teachOnly, s.teachOnly)
        m.update(\.teachNote, s.teachNote)
        m.update(\.activeProfileID, s.activeProfile)
        m.lastApp = s.lastAppId.map { ($0, s.lastAppName ?? $0) }
        m.update(\.forceOn, s.forceOn)
        m.update(\.forceHaltedNow, s.forceHalted)
        m.update(\.forceError, s.forceError)
        m.update(\.ffbFailures, s.ffb.failures)
        m.update(\.ffbSends, s.ffb.sends)
        m.forceNow = SIMD2(s.forceX, s.forceY)
        m.update(\.shakeGuard, s.shakeGuard)
        m.update(\.liveNow, s.liveNow)
        m.update(\.recordingFile, s.recording)
        m.update(\.apFlying, s.apFlying)
        m.update(\.dcsActive, s.dcsActive)
        m.feelStatus = s.feel
        if s.feel.notesSeq != notesSeq {
            notesSeq = s.feel.notesSeq
            for n in s.feel.notes { m.flight.coreNote(n) }
        }
        m.update(\.serialReady, s.serialReady)
        m.update(\.base, Dictionary(uniqueKeysWithValues: s.base.map { (BaseParam($0.param), Int($0.value)) }))
        m.update(\.baseOriginal, Dictionary(uniqueKeysWithValues: s.baseOriginal.map { (BaseParam($0.param), Int($0.value)) }))
        m.update(\.baseInfo, BaseInfo(firmware: s.baseInfo.firmware, mcuTemp: s.baseInfo.mcuTemp,
                                      calibration: s.baseInfo.calibration.map(Int.init)))
        m.update(\.baseError, s.baseError)
        m.update(\.thermalNote, s.thermal.note)
        m.update(\.thermalFactor, s.thermal.factor)
        m.update(\.thermalStale, s.thermal.stale)
        m.update(\.calibrationProgress, s.calibrationProgress.map(Int.init))
        m.update(\.calibrationNote, s.calibrationNote)
        m.update(\.twistCal, TwistCal(s.twistCal))
        m.update(\.lightsReady, s.lightsReady)
        m.update(\.keyColors, s.keyColors.map { $0.map(RGB.init) })
        m.update(\.gripLights, s.gripLights.map { $0.map(GripLight.init) })
        m.update(\.rowEffects, s.rowEffects.map { $0.flatMap(RowEffect.init) })
        m.update(\.rowBrightness, s.rowBrightness.map { $0.map(Int.init) })
        m.update(\.keyToggled, Set(s.keyToggled.map(Int.init)))
        m.update(\.lightNote, s.lightNote)
        m.update(\.travelProgress, s.travelProgress)
        m.update(\.canFindTravel, s.canFindTravel)
        applySim(s.sim, now: s.now, to: m)
        // the trail and the Buttons page's "a press selects its strip" are the screens' own
        m.afterSample(previous: pressedBefore)
    }

    private func apply(_ c: Config, to m: AppModel) {
        m.applying = true
        defer { m.applying = false }
        m.update(\.buttonNames, Dictionary(uniqueKeysWithValues: c.buttonNames.map { (Int($0.key), $0.value) }))
        m.update(\.axisNames, Dictionary(uniqueKeysWithValues: c.axisNames.map { (Int($0.key), $0.value) }))
        m.update(\.inputMap, c.inputMap.mapValues(Int.init))
        m.update(\.profiles, c.profiles.map(Profile.init))
        m.update(\.feel, FeelSettings(c.feel))
        m.update(\.simFeel, SimFeel(c.simFeel))
        m.update(\.aircraft, c.aircraft)
        m.update(\.aircraftPicked, c.aircraftPicked)
        m.update(\.aircraftTuned, c.aircraftTuned)
        AircraftProfile.load(c.aircraftChoices)
        m.update(\.feelSim, c.feelSim)
        m.update(\.sendStick, c.sendStick)
        m.update(\.thumbAsHat, c.thumbAsHat)
        m.update(\.followSimTrim, c.followSimTrim)
        m.update(\.followSimTrimRatio, c.followSimTrimRatio)
        m.update(\.travelShrink, c.travelShrink)
        m.update(\.dynPressure, c.dynPressure)
        m.update(\.thermal, c.thermal)
        m.update(\.apMovesStick, c.apMovesStick)
        m.update(\.leversToSim, c.leversToSim)
        m.update(\.reverseSlider, c.reverseSlider)
        m.update(\.reverseDial, c.reverseDial)
        m.update(\.travel, TravelLimits(left: c.travel.left, right: c.travel.right, forward: c.travel.forward, back: c.travel.back))
        m.update(\.keyPressLights, Dictionary(uniqueKeysWithValues: c.keyPressLights.map { (Int($0.key), KeyPressLight($0.value)) }))
        m.update(\.rowsLinked, c.rowsLinked)
        m.update(\.simEvents, c.simEvents)
        m.simLink.setAutopilotButton(c.simApButton.map(Int.init))
        m.flight.syncSound(c.flySound)
    }

    private func applySim(_ v: TrimCore.SimView, now: Double, to m: AppModel) {
        if v.json != simJSON {
            simJSON = v.json
            let obj = v.json.flatMap { $0.data(using: .utf8) }.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
            m.simLink.receive(obj)
        }
        m.simLink.tick(age: v.age, status: v.status, perSecond: v.perSec)
        m.update(\.dcsExportMissing, v.dcsExportMissing)
        if v.gamesJson != gamesJSON {
            gamesJSON = v.gamesJson
            if let o = Self.object(v.gamesJson) { m.simLink.receiveGames(o) }
        }
        if let a = v.gamesAge { m.simLink.gamesSeen(age: a) }
        var efb: [String: Any] = [:]
        if v.efbJson != efbJSON { efbJSON = v.efbJson; if let o = Self.object(v.efbJson) { efb["efb"] = o } }
        if v.nearJson != nearJSON {
            nearJSON = v.nearJson
            if let d = v.nearJson?.data(using: .utf8), let a = try? JSONSerialization.jsonObject(with: d) as? [[String: Any]] { efb["near"] = a }
        }
        if !efb.isEmpty { EFBState.receive(efb) }
        if v.airportsJson != airportsJSON {
            airportsJSON = v.airportsJson
            for (_, a) in Self.object(v.airportsJson) ?? [:] { if let a = a as? [String: Any] { EFBState.receive(["apt": a]) } }
        }
    }

    private static func object(_ s: String?) -> [String: Any]? {
        s.flatMap { $0.data(using: .utf8) }.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    }
}

// MARK: - key and mouse output (the core decides when; macOS does it)

final class MacHost: TrimCore.Host, @unchecked Sendable {
    private let source = CGEventSource(stateID: .hidSystemState)

    func key(code: UInt16, mods: UInt8, down: Bool) {
        guard let e = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down) else { return }
        e.flags = CGEventFlags(rawValue: KeyCombo.cgFlags(mods))
        e.post(tap: .cghidEventTap)
    }

    func mouse(action: TrimCore.MouseAction, down: Bool) {
        let loc = CGEvent(source: nil)?.location ?? .zero
        switch action {
        case .scrollUp, .scrollDown:
            guard down else { return }
            CGEvent(scrollWheelEvent2Source: source, units: .line, wheelCount: 1, wheel1: action == .scrollUp ? 3 : -3, wheel2: 0, wheel3: 0)?
                .post(tap: .cghidEventTap)
        case .left, .right, .middle:
            let (type, button): (CGEventType, CGMouseButton) = switch action {
            case .left: (down ? .leftMouseDown : .leftMouseUp, .left)
            case .right: (down ? .rightMouseDown : .rightMouseUp, .right)
            default: (down ? .otherMouseDown : .otherMouseUp, .center)
            }
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: loc, mouseButton: button)?
                .post(tap: .cghidEventTap)
        }
    }
}

// MARK: - conversions

extension KeyCombo {
    /// CGEventFlags bits ↔ trim-core's modifier bits (1 Ctrl, 2 Option, 4 Shift, 8 Cmd).
    static func cgFlags(_ mods: UInt8) -> UInt64 {
        var f: CGEventFlags = []
        if mods & 1 != 0 { f.insert(.maskControl) }
        if mods & 2 != 0 { f.insert(.maskAlternate) }
        if mods & 4 != 0 { f.insert(.maskShift) }
        if mods & 8 != 0 { f.insert(.maskCommand) }
        return f.rawValue
    }

    var coreMods: UInt8 {
        let f = CGEventFlags(rawValue: modifiers)
        return (f.contains(.maskControl) ? 1 : 0) | (f.contains(.maskAlternate) ? 2 : 0)
            | (f.contains(.maskShift) ? 4 : 0) | (f.contains(.maskCommand) ? 8 : 0)
    }

    init(_ c: TrimCore.KeyCombo) { self.init(keyCode: c.code, modifiers: Self.cgFlags(c.mods), label: c.label) }
    var core: TrimCore.KeyCombo { TrimCore.KeyCombo(code: keyCode, mods: coreMods, label: label) }
}

extension MouseAction {
    init(_ m: TrimCore.MouseAction) {
        switch m {
        case .left: self = .left
        case .right: self = .right
        case .middle: self = .middle
        case .scrollUp: self = .scrollUp
        case .scrollDown: self = .scrollDown
        }
    }
    var core: TrimCore.MouseAction {
        switch self {
        case .left: .left
        case .right: .right
        case .middle: .middle
        case .scrollUp: .scrollUp
        case .scrollDown: .scrollDown
        }
    }
}

extension ButtonAction {
    init(_ a: TrimCore.Action) {
        switch a {
        case .joystick: self = .joystick
        case .key(let c): self = .key(KeyCombo(c))
        case .mouse(let m): self = .mouse(MouseAction(m))
        case .macro(let steps):
            self = .macro(steps.map { MacroStep(id: UUID(uuidString: $0.id) ?? UUID(), key: KeyCombo($0.key),
                                                 holdMS: Int($0.holdMs), gapMS: Int($0.gapMs)) })
        case .sim(let e, let v): self = .sim(e, Int(v))
        }
    }
    var core: TrimCore.Action {
        switch self {
        case .joystick: .joystick
        case .key(let k): .key(combo: k.core)
        case .mouse(let m): .mouse(action: m.core)
        case .macro(let steps):
            .macro(steps: steps.map { TrimCore.MacroStep(id: $0.id.uuidString, key: $0.key.core,
                                                         holdMs: UInt32(max(0, $0.holdMS)), gapMs: UInt32(max(0, $0.gapMS))) })
        case .sim(let e, let v): .sim(event: e, value: Int64(v))
        }
    }
}

extension Profile {
    init(_ p: TrimCore.Profile) {
        self.init(id: p.id, name: p.name, apps: p.apps, appNames: p.appNames,
                  bindings: Dictionary(uniqueKeysWithValues: p.bindings.map { (Int($0.key), ButtonAction($0.value)) }))
    }
    var core: TrimCore.Profile {
        TrimCore.Profile(id: id, name: name, apps: apps, appNames: appNames,
                         bindings: Dictionary(uniqueKeysWithValues: bindings.map { (UInt32($0.key), $0.value.core) }))
    }
}

extension RGB {
    init(_ c: TrimCore.Rgb) { self.init(r: c.r, g: c.g, b: c.b) }
    var core: TrimCore.Rgb { TrimCore.Rgb(r: r, g: g, b: b) }
}

extension GripLight {
    init(_ l: TrimCore.GripLight) {
        self.init(color: RGB(l.color), brightness: Int(l.brightness), effect: Int(l.effect), source: Int(l.source))
    }
    var core: TrimCore.GripLight {
        TrimCore.GripLight(color: color.core, brightness: UInt8(clamping: brightness), effect: UInt8(clamping: effect),
                           source: UInt8(clamping: source))
    }
}

extension KeyPressLight {
    init(_ l: TrimCore.KeyPressLight) { self.init(mode: l.mode == .toggle ? .toggle : .held, color: RGB(l.color)) }
    var core: TrimCore.KeyPressLight { TrimCore.KeyPressLight(mode: mode == .toggle ? .toggle : .held, color: color.core) }
}

extension KeyPressLight.Mode {
    var core: TrimCore.PressMode { self == .toggle ? .toggle : .held }
}

extension RowEffect {
    init?(_ e: TrimCore.RowEffect) {
        switch e {
        case .steady: self = .steady
        case .breathing: self = .breathing
        case .dynamicBreathing: self = .dynamicBreathing
        case .blinking: self = .blinking
        case .flowing: self = .flowing
        case .off: self = .off
        }
    }
    var core: TrimCore.RowEffect {
        switch self {
        case .steady: .steady
        case .breathing: .breathing
        case .dynamicBreathing: .dynamicBreathing
        case .blinking: .blinking
        case .flowing: .flowing
        case .off: .off
        }
    }
}

extension BaseParam {
    init(_ p: TrimCore.BaseParam) {
        switch p {
        case .overall: self = .overall
        case .maxTorque: self = .maxTorque
        case .spring: self = .spring
        case .damper: self = .damper
        case .inertia: self = .inertia
        case .friction: self = .friction
        case .gameGain: self = .gameGain
        case .strengthRoll: self = .strengthRoll
        case .strengthPitch: self = .strengthPitch
        case .restRoll: self = .restRoll
        case .restPitch: self = .restPitch
        case .adaptiveCentering: self = .adaptiveCentering
        case .forceGate: self = .forceGate
        case .workMode: self = .workMode
        case .shifterLayout: self = .shifterLayout
        case .shiftAssist: self = .shiftAssist
        case .shiftResistance: self = .shiftResistance
        }
    }
    var core: TrimCore.BaseParam {
        switch self {
        case .overall: .overall
        case .maxTorque: .maxTorque
        case .spring: .spring
        case .damper: .damper
        case .inertia: .inertia
        case .friction: .friction
        case .gameGain: .gameGain
        case .strengthRoll: .strengthRoll
        case .strengthPitch: .strengthPitch
        case .restRoll: .restRoll
        case .restPitch: .restPitch
        case .adaptiveCentering: .adaptiveCentering
        case .forceGate: .forceGate
        case .workMode: .workMode
        case .shifterLayout: .shifterLayout
        case .shiftAssist: .shiftAssist
        case .shiftResistance: .shiftResistance
        }
    }
}

extension TwistCal {
    init(_ c: TrimCore.TwistCal) {
        switch c {
        case .idle: self = .idle
        case .resting(let p): self = .resting(progress: p)
        case let .calibrating(lo, hi, now, rest): self = .calibrating(min: Int(lo), max: Int(hi), now: Int(now), rest: Int(rest))
        case .done(let t): self = .done(t)
        case .failed(let t): self = .failed(t)
        }
    }
}

extension FeelSettings {
    init(_ f: TrimCore.FeelSettings) {
        self.init(strength: f.strength, spring: f.spring, damper: f.damper, friction: f.friction, inertia: f.inertia,
                  centerX: f.centerX, centerY: f.centerY)
    }
    var core: TrimCore.FeelSettings {
        TrimCore.FeelSettings(strength: strength, spring: spring, damper: damper, friction: friction, inertia: inertia,
                              centerX: centerX, centerY: centerY)
    }
}

extension SimFeel {
    init(_ f: TrimCore.SimFeel) {
        self.init()
        gWeight = f.gWeight; speedWeight = f.speedWeight; rollShare = f.rollShare; turbulence = f.turbulence
        buffet = f.buffet; guns = f.guns; ground = f.ground; engine = f.engine; systems = f.systems
        centring = f.centring; gRange = f.gRange; stallOnWarning = f.stallOnWarning
        trimPitch = f.trimPitch; trimRoll = f.trimRoll; droop = f.droop; shaker = f.shaker; brakes = f.brakes
        shimmy = f.shimmy; rateDamping = f.rateDamping
        shakerAoa = f.shakerAoa; shakerHz = f.shakerHz; onsetAoa = f.onsetAoa; stallAoa = f.stallAoa; rotor = f.rotor
        propDiameter = f.propDiameter; transonic = f.transonic; transonicMach = f.transonicMach; weapons = f.weapons
    }
    var core: TrimCore.SimFeel {
        TrimCore.SimFeel(gWeight: gWeight, speedWeight: speedWeight, rollShare: rollShare, turbulence: turbulence,
                         buffet: buffet, guns: guns, ground: ground, engine: engine, systems: systems, centring: centring,
                         gRange: gRange, stallOnWarning: stallOnWarning, trimPitch: trimPitch, trimRoll: trimRoll,
                         droop: droop, shaker: shaker, brakes: brakes, shimmy: shimmy, rateDamping: rateDamping,
                         shakerAoa: shakerAoa, shakerHz: shakerHz, onsetAoa: onsetAoa, stallAoa: stallAoa, rotor: rotor,
                         propDiameter: propDiameter, transonic: transonic, transonicMach: transonicMach, weapons: weapons)
    }
}

typealias TrimCoreAircraftChoice = TrimCore.AircraftChoice
