// The app's state: the stick as the UI sees it (sampled at display rate from the HID thread), what has
// been learned about it this session, the user's names for things, and the force-feedback feel.

import Foundation
import Observation
import AppKit
import SwiftUI

struct TrailPoint { let x: Double; let y: Double; let t: TimeInterval }

@MainActor
@Observable
final class AppModel {
    static let shared = AppModel()

    let stick = HIDStick()
    @ObservationIgnored lazy var ffb = ForceFeedback(stick: stick)

    private(set) var state = StickState()
    private(set) var connected = false
    private(set) var productName = ""
    private(set) var reportsPerSecond = 0
    /// Recent stick positions for the trail, newest last.
    private(set) var trail: [TrailPoint] = []
    /// Buttons pressed at least once this session or named before, in the order found.
    private(set) var knownButtons: [Int] = [] { didSet { if knownButtons != oldValue { save() } } }
    /// When each button was last pressed (for the strip's "just pressed" glow).
    private(set) var lastPress: [Int: TimeInterval] = [:]
    /// Where the base's wall sits in each direction; that point counts as full deflection (Model+Travel).
    var travel = TravelLimits()
    /// The travel finder while it runs.
    var travelProbe: TravelProbe?
    /// Roll and pitch straight from the sensor, before usable-travel scaling (-1…1, + right and + back).
    @ObservationIgnored var rawXY = SIMD2<Double>(0, 0)
    /// The base's travel-shaping settings, read once when its port opens (Model+Base, travel log).
    @ObservationIgnored var travelSettings = ""
    /// Lowest and highest value seen per axis this session.
    private(set) var axisRange: [ClosedRange<UInt16>?] = Array(repeating: nil, count: 8)

    var buttonNames: [Int: String] = [:] { didSet { save() } }
    var axisNames: [Int: String] = [:] { didSet { save() } }

    /// Trim's own effects (bump test now, sim telemetry later), sent as USB force-feedback effects.
    /// How the flight demos (and later sim telemetry) turn flight into force.
    var simFeel = SimFeel() { didSet { save(); aircraftFeelEdited() } }
    /// The aircraft profile the sim's feel comes from (picked from MSFS's aircraft name, or by hand).
    var aircraft: AircraftProfile.ID = AircraftProfile.other.id
    @ObservationIgnored var aircraftPicked = false
    var feel = FeelSettings() { didSet { save(); if forceOn { ffb.update(feel) } } }
    private(set) var forceOn = false
    @ObservationIgnored var hold = HoldState()
    /// Added by the flight demos each tick (x: + right, y: + back), nil when no demo is flying.
    @ObservationIgnored var simForce: SIMD2<Double>?
    /// The force being sent right now, for display.
    @ObservationIgnored var forceNow = SIMD2<Double>(0, 0)
    /// Set when the shake guard cuts force; nothing is sent until this time passes.
    @ObservationIgnored var shakeGuardUntil = 0.0
    private(set) var forceError: String?

    // MARK: stick layout
    /// Which HID button each physical input is ("data.up" → 12), learned by the teach pass.
    var inputMap: [String: Int] = [:] { didSet { save() } }
    /// Teach pass: the index in StickLayout.teachOrder being asked for, or nil when not teaching.
    var teachIndex: Int?
    var teachNote: String?
    /// Reteaching one input on its own (clicked on the drawing): its key.
    var teachOnly: String?

    // MARK: bindings
    @ObservationIgnored let engine = BindingEngine()
    var profiles: [Profile] = [Profile(name: "Everywhere")] { didSet { save(); pushBindings() } }
    /// The profile in charge right now (follows the frontmost app).
    private(set) var activeProfileID: UUID?
    /// The profile shown on the Buttons page.
    var editingProfileID: UUID?
    /// The control selected on the Buttons page.
    var selectedControl: Int?
    var hasAccessibility = BindingEngine.hasPermission
    @ObservationIgnored private var lastApp: (id: String, name: String)?

    var activeProfile: Profile { profiles.first { $0.id == activeProfileID } ?? profiles[0] }
    var editingIndex: Int { profiles.firstIndex { $0.id == editingProfileID } ?? 0 }

    // MARK: base settings (serial)
    @ObservationIgnored let serial = MozaSerial()
    /// What the base holds right now (or what we just asked it to hold).
    var base: [BaseParam: Int] = [:]
    /// The values the base had the first time Trim read it: "Restore" goes back to these.
    var baseOriginal: [BaseParam: Int] = [:]
    var baseInfo = BaseInfo()
    var serialReady = false
    var baseError: String?
    /// Motor calibration: nil when not running, else 0…100.
    var calibrationProgress: Int?
    var calibrationNote: String?
    var twistCal: TwistCal = .idle

    // lights
    var keyColors: [RGB?] = Array(repeating: nil, count: 8)
    var gripLights: [GripLight?] = [nil, nil]
    var lightsReady = false
    /// Per row (0 = buttons 1–4, 1 = 5–8): the base's effect (see `RowEffect`) and brightness 0–15.
    var rowEffects: [RowEffect?] = [nil, nil]
    var rowBrightness: [Int?] = [nil, nil]
    /// Both rows share one effect and brightness, started together so they pulse in step.
    var rowsLinked = true { didSet { save() } }
    /// What a base button's light does when you press it (button 1–8), and which switched ones are on now.
    var keyPressLights: [Int: KeyPressLight] = [:] { didSet { save() } }
    var keyToggled: Set<Int> = []
    var lightNote: String?
    @ObservationIgnored var pendingLightWrites: [String: DispatchWorkItem] = [:]
    @ObservationIgnored var pendingWrites: [BaseParam: DispatchWorkItem] = [:]
    @ObservationIgnored var infoTimer: Timer?

    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var rateTimer: Timer?

    /// Live flight data from MSFS on the PC (Fly/SimLink.swift), and the flight model the Fly page and live
    /// MSFS share. Owned here so live flying carries on when the Fly page isn't showing.
    let simLink = SimLink()
    let flight = FlightSim()
    /// MSFS's flight data drives the stick whenever it's coming (the MSFS page's main switch).
    var feelSim = UserDefaults.standard.object(forKey: "trim.feelSim") as? Bool ?? true {
        didSet { UserDefaults.standard.set(feelSim, forKey: "trim.feelSim") }
    }
    /// The stick goes to the PC as a joystick (through PC Viewer), so MSFS can fly with it.
    /// The POV mini stick also works the hat the PC sees (DCS's hat trims, MSFS's hat view). StickLink.thumbHat.
    var thumbAsHat = UserDefaults.standard.object(forKey: "trim.thumbAsHat") as? Bool ?? true {
        didSet { UserDefaults.standard.set(thumbAsHat, forKey: "trim.thumbAsHat") }
    }
    var sendStick = UserDefaults.standard.object(forKey: "trim.sendStick") as? Bool ?? true {
        didSet { UserDefaults.standard.set(sendStick, forKey: "trim.sendStick"); if !sendStick { stickLink.release() } }
    }
    @ObservationIgnored let stickLink = StickLink()
    /// DCS World's own force feedback, relayed from the PC (Fly/DCSForce.swift).
    @ObservationIgnored let dcsForce = DCSForce()
    /// Flight recordings for the Rust core's golden tests (Model+Record.swift).
    @ObservationIgnored let recorder = FlightRecorder()
    var recording = false
    @ObservationIgnored var recordedCfg: RecordedCfg?
    /// With the sim's autopilot on, the stick moves itself to where the autopilot has the controls.
    var apMovesStick = UserDefaults.standard.object(forKey: "trim.apMovesStick") as? Bool ?? true {
        didSet { UserDefaults.standard.set(apMovesStick, forKey: "trim.apMovesStick") }
    }

    private init() {
        load()
        loadAircraft()
        EFBState.shared.send = { [weak self] name, value in self?.stickLink.event(name, value) }
        let engine = self.engine
        stick.onChange = { engine.handle($0) }
        stick.start()
        pushBindings()
        NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] n in
            let app = n.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            MainActor.assumeIsolated { self?.frontmostChanged(app) }
        }
        frontmostChanged(NSWorkspace.shared.frontmostApplication)
        simLink.onAutopilot = { [weak self] n, on in self?.simAutopilotLight(n, on: on) }
        simLink.onAutopilotButtonMoved = { [weak self] old in if let old { self?.simAutopilotLight(old, on: false) } }
        simLink.onPacket = { [recorder] obj in
            if recorder.isOn { recorder.write(["k": "sim", "t": Date.timeIntervalSinceReferenceDate, "obj": obj]) }
        }
        dcsForce.onLine = { [recorder] o in
            if recorder.isOn { recorder.write(["k": "ffb", "t": Date.timeIntervalSinceReferenceDate, "o": o]) }
        }
        simLink.start()
        dcsForce.start()
        flight.run(self)
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 120, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.sample() }
        }
        rateTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.reportsPerSecond = self.stick.takeReportCount()
                if !self.hasAccessibility { self.hasAccessibility = BindingEngine.hasPermission }
            }
        }
    }

    private func sample() {
        let c = stick.isConnected
        if c != connected {
            connected = c
            productName = stick.productName
            if !c { forceOn = false; trail = []; closeBase() } else { openBase() }
        }
        var s = stick.state
        s.axes[5] = Self.shapeTwist(s.axes[5], deadzone: twistDeadzone)   // twist deadzone from calibration (Model+Twist)
        let now = Date.timeIntervalSinceReferenceDate
        rawXY = SIMD2(s.normalized(0), s.normalized(1))
        if c { tickTravel(now: now, raw: rawXY) }
        if !travel.isFull {                                                // the wall counts as full deflection (Model+Travel)
            s.axes[0] = travel.shape(s.axes[0], axis: 0)
            s.axes[1] = travel.shape(s.axes[1], axis: 1)
        }
        if s != state {
            var newly = s.pressed.filter { !state.isPressed($0) }
            if let h = s.hat, h != state.hat { newly.append(Control.hatBase + h) }
            for n in newly {
                lastPress[n] = now
                if !knownButtons.contains(n) { knownButtons.append(n); knownButtons.sort() }
                pressedNow?(n)
                if teachIndex != nil || teachOnly != nil { teach(n) } else { keyLightPressed(hid: n) }
            }
            for n in state.pressed where !s.isPressed(n) {
                keyLightReleased(hid: n)
            }
            for i in 0..<8 where c {
                let v = s.axes[i]
                if let r = axisRange[i] { axisRange[i] = min(r.lowerBound, v)...max(r.upperBound, v) } else { axisRange[i] = v...v }
            }
            state = s
        }
        if c {
            trail.append(TrailPoint(x: s.normalized(0), y: s.normalized(1), t: now))
            if let i = trail.firstIndex(where: { now - $0.t < 0.9 }), i > 0 { trail.removeFirst(i) }
        }
        tickForce(now: now)
        if sendStick && c { stickLink.send(state, now: now, centreXY: flight.apFlying, thumbAsHat: thumbAsHat) }
        if leversToSim && sendStick && c { sendLevers(now: now) }
    }

    /// The base's slider and dial work the aircraft's throttle and mixture in MSFS directly, without binding
    /// anything in MSFS's controls. Only once each has moved this session, so a lever that isn't there never
    /// slams the throttle shut; sent on a real change, at most 25 times a second.
    var leversToSim = UserDefaults.standard.object(forKey: "trim.leversToSim") as? Bool ?? true {
        didSet { UserDefaults.standard.set(leversToSim, forKey: "trim.leversToSim") }
    }
    /// Which way round each lever works: the dial runs backwards for mixture out of the box.
    var reverseSlider = UserDefaults.standard.object(forKey: "trim.reverseSlider") as? Bool ?? false {
        didSet { UserDefaults.standard.set(reverseSlider, forKey: "trim.reverseSlider"); leverSent[6] = nil }
    }
    var reverseDial = UserDefaults.standard.object(forKey: "trim.reverseDial") as? Bool ?? true {
        didSet { UserDefaults.standard.set(reverseDial, forKey: "trim.reverseDial"); leverSent[7] = nil }
    }
    @ObservationIgnored private var leverSent: [Int: (value: Int, at: Double)] = [:]

    private func sendLevers(now: Double) {
        for (axis, event) in [(6, "THROTTLE_SET"), (7, "MIXTURE_SET")] where axisIsLive(axis) {
            var f = max(0, min(1, (state.normalized(axis) + 1) / 2))
            if axis == 6 ? reverseSlider : reverseDial { f = 1 - f }
            let v = Int((f * 16383).rounded())
            let last = leverSent[axis]
            let moved = last.map { abs($0.value - v) > 60 || (v != $0.value && (v == 0 || v == 16383)) } ?? true
            guard moved, now - (last?.at ?? 0) >= 0.04 else { continue }
            leverSent[axis] = (v, now)
            stickLink.event(event, v)
        }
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

    // MARK: - teach pass

    var teachTarget: PhysicalInput? {
        if let k = teachOnly { return StickLayout.teachOrder.first { $0.key == k } }
        return teachIndex.flatMap { $0 < StickLayout.teachOrder.count ? StickLayout.teachOrder[$0] : nil }
    }

    /// Learns just this input from the next press; the rest of the map stays.
    func teachOne(_ key: String) {
        guard connected else { return }
        teachIndex = nil
        teachNote = nil
        teachOnly = key
    }

    func startTeaching() {
        teachOnly = nil
        inputMap = [:]
        teachNote = nil
        teachIndex = 0
    }

    func skipTeach() { advanceTeach() }

    func backTeach() {
        guard let i = teachIndex, i > 0 else { return }
        teachIndex = i - 1
        inputMap[StickLayout.teachOrder[i - 1].key] = nil
        teachNote = nil
    }

    func stopTeaching() { teachIndex = nil; teachOnly = nil; teachNote = nil }

    @ObservationIgnored private var lastTaught = Date.distantPast

    private func teach(_ n: Int) {
        // one input per press, even if two buttons go down in the same instant
        guard let target = teachTarget, n < Control.hatBase, Date().timeIntervalSince(lastTaught) > 0.15 else { return }
        if teachOnly != nil {
            // a single reteach wins: whatever input had this button before gives it up
            let previous = inputMap.first { $0.value == n && $0.key != target.key }?.key
            if let previous { inputMap[previous] = nil }
            inputMap[target.key] = n
            lastTaught = Date()
            if !knownButtons.contains(n) { knownButtons.append(n); knownButtons.sort() }
            teachOnly = nil
            let moved = previous.flatMap { k in StickLayout.teachOrder.first { $0.key == k } }.map { " (it was \(StickLayout.label($0)); that one is now unknown)" } ?? ""
            teachNote = "\(StickLayout.label(target)) is B\(n + 1)\(moved)."
            return
        }
        if let other = inputMap.first(where: { $0.value == n }), other.key != target.key {
            let name = StickLayout.teachOrder.first { $0.key == other.key }.map(StickLayout.label) ?? other.key
            teachNote = "B\(n + 1) is already \(name). Press \(StickLayout.label(target)), or skip it."
            return
        }
        inputMap[target.key] = n
        lastTaught = Date()
        if !knownButtons.contains(n) { knownButtons.append(n); knownButtons.sort() }
        teachNote = nil
        advanceTeach()
    }

    private func advanceTeach() {
        guard let i = teachIndex else { return }
        teachIndex = i + 1 < StickLayout.teachOrder.count ? i + 1 : nil
        if teachIndex == nil { teachNote = "Done. Your stick is mapped." }
    }

    /// Set by the Buttons page: a stick press selects its strip.
    @ObservationIgnored var pressedNow: ((Int) -> Void)?

    func isPressed(_ id: Int) -> Bool {
        id >= Control.hatBase ? state.hat == id - Control.hatBase : state.isPressed(id)
    }

    // MARK: - profiles

    private func frontmostChanged(_ app: NSRunningApplication?) {
        guard let app, let id = app.bundleIdentifier, id != Bundle.main.bundleIdentifier else { return }
        lastApp = (id, app.localizedName ?? id)
        let p = profiles.first { $0.apps.contains(id) } ?? profiles[0]
        if p.id != activeProfileID { activeProfileID = p.id; pushBindings() }
    }

    /// The app that was in front before Trim, for "add this app to a profile".
    var lastAppName: String? { lastApp?.name }
    var lastAppID: String? { lastApp?.id }

    private func pushBindings() {
        // an app profile inherits Everywhere's bindings and overrides the ones it sets
        engine.use(profiles[0].bindings.merging(activeProfile.bindings) { _, mine in mine })
    }

    func action(for id: Int, in profile: Profile? = nil) -> ButtonAction {
        let p = profile ?? activeProfile
        return p.bindings[id] ?? (p.apps.isEmpty ? .joystick : profiles[0].bindings[id] ?? .joystick)
    }

    func setAction(_ a: ButtonAction, for id: Int) {
        let i = editingIndex
        if a == .joystick { profiles[i].bindings[id] = nil } else { profiles[i].bindings[id] = a }
        if !knownButtons.contains(id) { knownButtons.append(id); knownButtons.sort() }
    }

    func addProfile(forApp id: String, name: String) {
        if let i = profiles.firstIndex(where: { $0.apps.contains(id) }) { editingProfileID = profiles[i].id; return }
        let p = Profile(name: name, apps: [id], appNames: [name])
        profiles.append(p)
        editingProfileID = p.id
        if lastApp?.id == id { activeProfileID = p.id; pushBindings() }
    }

    func deleteProfile(_ id: UUID) {
        guard let i = profiles.firstIndex(where: { $0.id == id }), i > 0 else { return }
        profiles.remove(at: i)
        if editingProfileID == id { editingProfileID = profiles[0].id }
        if activeProfileID == id { activeProfileID = profiles[0].id; pushBindings() }
    }

    func name(ofAxis i: Int) -> String {
        if let n = axisNames[i], !n.isEmpty { return n }
        return ["Roll", "Pitch", "Z", "Thumb X", "Thumb Y", "Twist", "Slider", "Dial"][i]
    }

    func forget(button n: Int) {
        knownButtons.removeAll { $0 == n }
        buttonNames[n] = nil
    }

    // MARK: - force

    func setForce(_ on: Bool) {
        guard connected || !on else { return }
        if on { ffb.enable(feel) } else { ffb.stopAll() }
        forceOn = on
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in self?.forceError = self?.ffb.lastError }
    }

    func stopForce() {
        ffb.stopAll()
        forceOn = false
    }

    // MARK: - persistence

    private struct Saved: Codable {
        var buttonNames: [Int: String]
        var axisNames: [Int: String]
        var feel: FeelSettings
        var profiles: [Profile]?
        var knownButtons: [Int]?
        var inputMap: [String: Int]?
        var keyPressLights: [Int: KeyPressLight]?
        var rowsLinked: Bool?
        var simFeel: SimFeel?
    }

    @ObservationIgnored private var loading = false

    private func save() {
        guard !loading else { return }
        let s = Saved(buttonNames: buttonNames, axisNames: axisNames, feel: feel, profiles: profiles, knownButtons: knownButtons, inputMap: inputMap, keyPressLights: keyPressLights, rowsLinked: rowsLinked, simFeel: simFeel)
        if let d = try? JSONEncoder().encode(s) { UserDefaults.standard.set(d, forKey: "trim.v1") }
    }

    private func load() {
        loadTravel()
        loading = true
        defer { loading = false }
        guard let d = UserDefaults.standard.data(forKey: "trim.v1"), let s = try? JSONDecoder().decode(Saved.self, from: d) else { return }
        buttonNames = s.buttonNames
        axisNames = s.axisNames
        feel = s.feel
        // the trim point is for this session: a launch starts centred (a saved one far forward pinned the stick)
        feel.centerX = 0
        feel.centerY = 0
        if let p = s.profiles, !p.isEmpty { profiles = p }
        // drop inputs the drawing no longer has (CTL used to be drawn as up/down)
        let valid = Set(StickLayout.teachOrder.map(\.key))
        inputMap = (s.inputMap ?? [:]).filter { valid.contains($0.key) }
        keyPressLights = s.keyPressLights ?? [:]
        rowsLinked = s.rowsLinked ?? true
        simFeel = s.simFeel ?? SimFeel()
        let bound = profiles.flatMap { $0.bindings.keys }
        knownButtons = Array(Set(s.buttonNames.keys).union(bound).union(s.knownButtons ?? [])).sorted()
    }
}
