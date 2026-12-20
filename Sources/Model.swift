// The app's state as the screens see it. trim-core (core/) does the work: it reads the base, runs the force, the
// buttons and the lights, and talks to the sims. CoreBridge copies its snapshot into these properties at display
// rate; the methods and setters below send the screens' changes to it as commands.

import AppKit
import Foundation
import Observation
import SwiftUI
import TrimCore

struct TrailPoint { let x: Double; let y: Double; let t: TimeInterval }

@MainActor
@Observable
final class AppModel {
    static let shared = AppModel()

    @ObservationIgnored let bridge = CoreBridge()
    /// True while CoreBridge copies the core's state in (so the setters don't send it straight back).
    @ObservationIgnored var applying = false
    /// The core's clock at the last snapshot.
    @ObservationIgnored var coreNow = 0.0

    /// Sets a property only when it changed, so an unchanged value never redraws a screen.
    func update<T: Equatable>(_ kp: ReferenceWritableKeyPath<AppModel, T>, _ v: T) {
        if self[keyPath: kp] != v { self[keyPath: kp] = v }
    }

    // MARK: the stick
    var state = StickState()
    var connected = false
    var productName = ""
    var reportsPerSecond = 0
    /// Recent stick positions for the trail, newest last.
    private(set) var trail: [TrailPoint] = []
    var knownButtons: [Int] = []
    /// When each button was last pressed (for the strip's "just pressed" glow).
    var lastPress: [Int: TimeInterval] = [:]
    /// Roll and pitch straight from the sensor, before usable-travel scaling (-1…1, + right and + back).
    @ObservationIgnored var rawXY = SIMD2<Double>(0, 0)
    var axisRange: [ClosedRange<UInt16>?] = Array(repeating: nil, count: 8)
    var travel = TravelLimits()
    var travelProgress: Double?
    var canFindTravel = false

    var buttonNames: [Int: String] = [:] {
        didSet {
            guard !applying else { return }
            for k in Set(buttonNames.keys).union(oldValue.keys) where buttonNames[k] != oldValue[k] {
                bridge.send(.setButtonName(id: UInt32(k), name: buttonNames[k] ?? ""))
            }
        }
    }
    var axisNames: [Int: String] = [:] {
        didSet {
            guard !applying else { return }
            for k in Set(axisNames.keys).union(oldValue.keys) where axisNames[k] != oldValue[k] {
                bridge.send(.setAxisName(axis: UInt32(k), name: axisNames[k] ?? ""))
            }
        }
    }

    // MARK: feel
    var simFeel = SimFeel() { didSet { if !applying && simFeel != oldValue { bridge.send(.setSimFeel(feel: simFeel.core)) } } }
    var aircraft = "other"
    var aircraftPicked = false
    var aircraftTuned = false
    var feel = FeelSettings() { didSet { if !applying && feel != oldValue { bridge.send(.setFeel(feel: feel.core)) } } }
    var forceOn = false
    var forceHaltedNow = false
    @ObservationIgnored var forceNow = SIMD2<Double>(0, 0)
    var shakeGuard = false
    var forceError: String?
    /// Stream reports the base refused, and sent, since the force channel opened (trim-core's ffb counters).
    var ffbFailures: UInt64 = 0
    var ffbSends: UInt64 = 0
    /// Live sim data is driving the stick (no demo flying).
    var liveNow = false
    /// The flight recording trim-core is writing ("Record this flight"), nil when off.
    var recordingFile: String?
    var recording: Bool { recordingFile != nil }
    /// Where the recordings go (the core's log folder).
    var recordingsFolder: URL { bridge.logDir.appendingPathComponent("recordings", isDirectory: true) }
    /// Saves the flight data and every force Trim sends (trim-replay's format), for checking the core against it.
    func startRecording() { bridge.send(.setRecording(on: true)) }
    func stopRecording() { bridge.send(.setRecording(on: false)) }
    /// The sim's autopilot has the stick.
    var apFlying = false
    var dcsActive = false
    @ObservationIgnored var feelStatus = FeelStatus(liveNote: nil, ghostOn: false, speed: 0, load: 1, aoa: 0, stall: 0, turb: 0,
                                                   buffet: 0, pitchWeight: 1, rollWeight: 1, envelope: 0, simForceX: 0,
                                                   simForceY: 0, trimCentreX: 0, trimCentreY: 0, droop: 0, shaker: 0,
                                                   notes: [], notesSeq: 0)

    // MARK: stick layout
    /// Which HID button each physical input is ("data.up" → 12), learned by the teach pass.
    var inputMap: [String: Int] = [:]
    var teachIndex: Int?
    var teachNote: String?
    var teachOnly: String?

    // MARK: bindings
    var profiles: [Profile] = [Profile(name: "Everywhere")]
    /// The profile in charge right now (follows the frontmost app).
    var activeProfileID: String?
    /// The profile shown on the Buttons page.
    var editingProfileID: String?
    /// The control selected on the Buttons page.
    var selectedControl: Int?
    var hasAccessibility = BindingEngine.hasPermission
    @ObservationIgnored var lastApp: (id: String, name: String)?

    var activeProfile: Profile { profiles.first { $0.id == activeProfileID } ?? profiles[0] }
    var editingIndex: Int { profiles.firstIndex { $0.id == editingProfileID } ?? 0 }

    // MARK: the base's own settings
    var base: [BaseParam: Int] = [:]
    var baseOriginal: [BaseParam: Int] = [:]
    var baseInfo = BaseInfo()
    var serialReady = false
    var baseError: String?
    /// MOZA Cockpit removed Trim's line from DCS's Export.lua while DCS runs (the agent's status says so).
    var dcsExportMissing = false
    static let dcsExportMissingText = "MOZA Cockpit removed Trim's DCS line. It goes back automatically when DCS closes; until then Trim gets no DCS data."
    /// Motor temperature protection: what the Force page says (nil: nothing), how much of Trim's force goes out.
    var thermalNote: String?
    var thermalFactor = 1.0
    var thermalStale = false
    var calibrationProgress: Int?
    var calibrationNote: String?
    var twistCal: TwistCal = .idle {
        didSet { if !applying && twistCal == .idle && oldValue != .idle { bridge.send(.cancelTwistCal) } }
    }
    nonisolated static let twistMinSweep = 60
    nonisolated static let centreTolerance = 12

    // MARK: lights
    var keyColors: [RGB?] = Array(repeating: nil, count: 8)
    var gripLights: [GripLight?] = [nil, nil]
    var lightsReady = false
    var rowEffects: [RowEffect?] = [nil, nil]
    var rowBrightness: [Int?] = [nil, nil]
    var rowsLinked = true
    /// The sim events a button can send (trim-core's list).
    var simEvents: [String] = []
    var keyPressLights: [Int: KeyPressLight] = [:]
    var keyToggled: Set<Int> = []
    var lightNote: String?

    // MARK: the sim
    /// Live flight data from the PC (through trim-core's link), and the Practice demo's flight model.
    let simLink = SimLink()
    let flight = FlightSim()
    var feelSim = true { didSet { flag(.feelSim, feelSim, oldValue) } }
    var sendStick = true { didSet { flag(.sendStick, sendStick, oldValue) } }
    /// The POV mini stick also works the hat the PC sees (DCS's hat trims, MSFS's hat view). trim-core thumbhat.rs.
    var thumbAsHat = true { didSet { flag(.thumbAsHat, thumbAsHat, oldValue) } }
    var apMovesStick = true { didSet { flag(.apMovesStick, apMovesStick, oldValue) } }
    /// The spring's centre moves with the sim's trim; the stick goes to the PC measured from it (trim-core trimfollow.rs).
    var followSimTrim = true { didSet { flag(.followSimTrim, followSimTrim, oldValue) } }
    /// Speed feel from the sim's dynamic pressure rather than airspeed alone (trim-feel FeelOptions::dyn_pressure).
    var dynPressure = true { didSet { flag(.dynPressure, dynPressure, oldValue) } }
    /// Motor temperature protection's limits, °C (trim-core thermal.rs): Trim scales its own force, never the base's.
    var thermal = ThermalLimits(fullBelow: 45, halfAt: 55, stopAt: 60) {
        didSet { if !applying && thermal != oldValue { bridge.send(.setThermal(limits: thermal)) } }
    }
    /// The stick's travel shrinks with speed (trim-feel FeelOptions::travel_shrink). Off by default.
    var travelShrink = false { didSet { flag(.travelShrink, travelShrink, oldValue) } }
    /// How much of the sim's trim the stick follows, 0…1 (1 "Full").
    var followSimTrimRatio = 1.0 {
        didSet { if !applying && followSimTrimRatio != oldValue { bridge.send(.setFollowSimTrimRatio(ratio: followSimTrimRatio)) } }
    }
    var leversToSim = true { didSet { flag(.leversToSim, leversToSim, oldValue) } }
    var reverseSlider = false { didSet { flag(.reverseSlider, reverseSlider, oldValue) } }
    var reverseDial = true { didSet { flag(.reverseDial, reverseDial, oldValue) } }

    private func flag(_ f: Flag, _ on: Bool, _ old: Bool) {
        if !applying && on != old { bridge.send(.setFlag(flag: f, on: on)) }
    }

    /// Set by the Buttons page: a stick press selects its strip.
    @ObservationIgnored var pressedNow: ((Int) -> Void)?
    @ObservationIgnored private var rateTimer: Timer?

    private init() {
        EFBState.shared.send = { [weak self] name, value in self?.simEvent(name, value) }
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] n in
            let app = n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            MainActor.assumeIsolated { self?.frontmostChanged(app) }
        }
        bridge.start(self)
        frontmostChanged(NSWorkspace.shared.frontmostApplication)
        flight.run(self)
        rateTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                if !self.hasAccessibility { self.hasAccessibility = BindingEngine.hasPermission }
            }
        }
    }

    /// After each snapshot: the trail, and the Buttons page's press-to-select.
    func afterSample(previous: StickState) {
        let now = Date.timeIntervalSinceReferenceDate
        if connected {
            trail.append(TrailPoint(x: state.normalized(0), y: state.normalized(1), t: now))
            if let i = trail.firstIndex(where: { now - $0.t < 0.9 }), i > 0 { trail.removeFirst(i) }
        } else if !trail.isEmpty {
            trail = []
        }
        guard let pressedNow, state != previous else { return }
        var newly = state.pressed.filter { !previous.isPressed($0) }
        if let h = state.hat, h != previous.hat { newly.append(Control.hatBase + h) }
        for n in newly { pressedNow(n) }
    }

    /// An axis counts as present once it has moved more than a sliver this session.
    func axisIsLive(_ i: Int) -> Bool {
        guard let r = axisRange[i] else { return false }
        return Int(r.upperBound) - Int(r.lowerBound) > 1300
    }

    func name(ofButton n: Int) -> String {
        if let s = buttonNames[n], !s.isEmpty { return s }
        return input(forButton: n).map(StickLayout.label) ?? ""
    }

    func input(forButton n: Int) -> PhysicalInput? {
        guard let key = inputMap.first(where: { $0.value == n })?.key else { return nil }
        return StickLayout.teachOrder.first { $0.key == key }
    }

    func isInputPressed(_ key: String) -> Bool { inputMap[key].map(isPressed) ?? false }

    func isPressed(_ id: Int) -> Bool {
        id >= Control.hatBase ? state.hat == id - Control.hatBase : state.isPressed(id)
    }

    func name(ofAxis i: Int) -> String {
        if let n = axisNames[i], !n.isEmpty { return n }
        return ["Roll", "Pitch", "Z", "Thumb X", "Thumb Y", "Twist", "Slider", "Dial"][i]
    }

    func forget(button n: Int) { bridge.send(.forgetButton(id: UInt32(n))) }

    // MARK: - teach pass

    var teachTarget: PhysicalInput? {
        if let k = teachOnly { return StickLayout.teachOrder.first { $0.key == k } }
        return teachIndex.flatMap { $0 < StickLayout.teachOrder.count ? StickLayout.teachOrder[$0] : nil }
    }

    func teachOne(_ key: String) { bridge.send(.teachOne(key: key)) }
    func startTeaching() { bridge.send(.startTeaching) }
    func skipTeach() { bridge.send(.skipTeach) }
    func backTeach() { bridge.send(.backTeach) }
    func stopTeaching() { bridge.send(.stopTeaching) }

    // MARK: - profiles

    private func frontmostChanged(_ app: NSRunningApplication?) {
        guard let app, let id = app.bundleIdentifier, id != Bundle.main.bundleIdentifier else { return }
        bridge.send(.frontmostApp(id: id, name: app.localizedName ?? id))
    }

    /// The app that was in front before Trim, for "add this app to a profile".
    var lastAppName: String? { lastApp?.name }
    var lastAppID: String? { lastApp?.id }

    func action(for id: Int, in profile: Profile? = nil) -> ButtonAction {
        let p = profile ?? activeProfile
        return p.bindings[id] ?? (p.apps.isEmpty ? .joystick : profiles[0].bindings[id] ?? .joystick)
    }

    func setAction(_ a: ButtonAction, for id: Int) {
        let p = profiles[editingIndex]
        // shown at once; the core confirms with its next config
        if a == .joystick { profiles[editingIndex].bindings[id] = nil } else { profiles[editingIndex].bindings[id] = a }
        bridge.send(.setAction(profile: p.id, id: UInt32(id), action: a.core))
    }

    func addProfile(forApp id: String, name: String) {
        if let p = profiles.first(where: { $0.apps.contains(id) }) { editingProfileID = p.id; return }
        bridge.send(.addProfile(appId: id, name: name))
        // pick the new profile for editing once the core has it
        editingProfileID = bridge.core.config().profiles.first { $0.apps.contains(id) }?.id
    }

    func deleteProfile(_ id: String) {
        if editingProfileID == id { editingProfileID = profiles.first?.id }
        bridge.send(.deleteProfile(id: id))
    }

    // MARK: - force

    var forceHalted: Bool { forceHaltedNow }

    func setForce(_ on: Bool) { bridge.send(.setForce(on: on)) }
    func stopForce() { bridge.send(.stopForce) }
    /// The emergency stop: stops Trim's effects and closes the base's gate at once.
    func haltForce() { bridge.send(.haltForce) }
    func resumeForce() { bridge.send(.resumeForce) }
    func pulse(x: Double, y: Double, ms: Int) { bridge.send(.pulse(x: x, y: y, ms: UInt16(clamping: ms))) }

    var trimPoint: SIMD2<Double> { SIMD2(feel.centerX, feel.centerY) }
    var isTrimmed: Bool { (abs(feel.centerX) > 0.01 || abs(feel.centerY) > 0.01) && !liveNow }

    func setTrim(x: Double, y: Double) {
        feel.centerX = max(-1, min(1, x))
        feel.centerY = max(-1, min(1, y))
    }

    // MARK: - the base

    func setBase(_ p: BaseParam, _ value: Int) {
        base[p] = value
        bridge.send(.setBase(param: p.core, value: Int32(value)))
    }

    func restoreBase() { bridge.send(.restoreBase) }
    func calibrateMotor() { bridge.send(.calibrateMotor) }
    var baseChanged: Bool { baseOriginal.contains { $0.key != .forceGate && base[$0.key] != $0.value } }

    func startTwistCal() { bridge.send(.startTwistCal) }
    func finishTwistCal() { bridge.send(.finishTwistCal) }
    func cancelTwistCal() { bridge.send(.cancelTwistCal) }

    func findTravel() { bridge.send(.findTravel) }
    func cancelTravel() { bridge.send(.cancelTravel) }
    func resetTravel() { bridge.send(.resetTravel) }

    // MARK: - lights

    func setKeyColor(_ n: Int, _ c: RGB) {
        keyColors[n - 1] = c
        bridge.send(.setKeyColor(button: UInt8(n), color: c.core))
    }

    func setAllKeys(_ c: RGB) {
        keyColors = Array(repeating: c, count: 8)
        bridge.send(.setAllKeys(color: c.core))
    }

    func setRowEffect(_ row: Int, _ e: RowEffect) {
        if rowsLinked { rowEffects = [e, e] } else { rowEffects[row] = e }
        bridge.send(.setRowEffect(row: UInt8(row), effect: e.core))
    }

    func setRowsLinked(_ on: Bool) {
        rowsLinked = on
        bridge.send(.setFlag(flag: .rowsLinked, on: on))
    }

    func setRowBrightness(_ row: Int, _ v: Int) {
        if rowsLinked { rowBrightness = [v, v] } else { rowBrightness[row] = v }
        bridge.send(.setRowBrightness(row: UInt8(row), value: Int32(v)))
    }

    func setPressLight(_ n: Int, _ l: KeyPressLight?) {
        keyPressLights[n] = l
        bridge.send(.setPressLight(button: UInt8(n), light: l?.core))
    }

    func setAllPressLights(mode: KeyPressLight.Mode?, color: RGB) {
        for n in 1...8 { keyPressLights[n] = mode.map { KeyPressLight(mode: $0, color: color) } }
        bridge.send(.setAllPressLights(mode: mode?.core, color: color.core))
    }

    func setGrip(_ part: Int, _ l: GripLight) {
        guard part < gripLights.count, gripLights[part] != nil else { return }
        gripLights[part] = l
        bridge.send(.setGrip(part: UInt8(part), light: l.core))
    }

    // MARK: - aircraft

    func pickAircraft(_ id: String) { bridge.send(.pickAircraft(id: id)) }
    func resetAircraftFeel() { bridge.send(.resetAircraftFeel) }

    // MARK: - the sim

    /// A sim event to the PC (autopilot, gear, flaps, LAUNCH:<game>, AIRPORT:<icao>, …).
    func simEvent(_ name: String, _ value: Int = 0) { bridge.send(.simEvent(name: name, value: Int64(value))) }

    func setSimAutopilotButton(_ n: Int?) { bridge.send(.setSimApButton(button: n.map { UInt8(clamping: $0) })) }
}
