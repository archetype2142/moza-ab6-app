import SwiftUI
import TrimCore

/// Force: the base's own feel (stored in the base, always on, with or without Trim running), its limits,
/// where it rests (trim), and how strong game and Trim effects come through.
struct ForceView: View {
    @Bindable var model: AppModel

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    header
                    group("Stick feel", trailing: restoreButton) {
                        row("Overall strength", "Scales every force the base makes, its own and the game's.", .overall)
                        row("Centre spring", "How hard the stick pulls back to where it rests.", .spring)
                        row("Damping", "Resists fast movement, like moving through oil.", .damper)
                        row("Friction", "Resists any movement; holds the stick where you leave it.", .friction)
                        row("Weight", "Inertia: slow to start moving and slow to stop.", .inertia)
                    }
                    group("Limits") {
                        row("Max torque", "The ceiling for everything. Lower it while you're getting used to the base.", .maxTorque)
                        row("Roll strength", "Force left and right, relative to the rest.", .strengthRoll)
                        row("Pitch strength", "Force forward and back, relative to the rest.", .strengthPitch)
                        toggleRow("Adaptive centring", "The base adds centring force when you let go of the stick.", .adaptiveCentering)
                    }
                    if model.base[.workMode] != nil { modeGroup }
                    group("Game and Trim effects") {
                        row("Game force", "How strongly force effects from games come through.", .gameGain)
                        effectsRow
                    }
                    thermalGroup
                    VStack(alignment: .leading, spacing: 8) {
                        SectionLabel(text: "Trim's force now")
                        ForceGraph(bridge: model.bridge)
                    }
                    group("Calibration") {
                        HStack(spacing: 18) {
                            RowText(title: "Travel", detail: "The base measures its travel by itself every time it's switched on. To redo it, switch the base off and on with your hands off the stick.")
                            Spacer()
                            Text(travelStatus)
                                .font(Theme.mono(12, .semibold))
                                .foregroundStyle(model.baseInfo.calibration == 3 ? Theme.conflict : (model.baseInfo.calibration == 1 ? Theme.live : Theme.ink))
                        }
                        .padding(.horizontal, 16).padding(.vertical, 13)
                        .background(Theme.plate)
                        usableTravelRow
                        motorRow
                        twistRow
                    }
                    if let e = model.baseError ?? model.forceError {
                        Text(e).font(.system(size: 12)).foregroundStyle(Theme.conflict)
                    }
                }
                .padding(EdgeInsets(top: 22, leading: 26, bottom: 26, trailing: 26))
            }
            .frame(minWidth: 460, maxWidth: .infinity)

            Rectangle().fill(Theme.ruleSoft).frame(width: 1)

            TrimPad(model: model)
                .frame(width: 380)
        }
        .background(Theme.ground)
        .disabled(!model.connected)
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Force feedback")
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(Theme.ink)
            Text(status)
                .font(.system(size: 12.5))
                .foregroundStyle(Theme.ink3)
            if let t = model.thermalNote {
                Text(t)
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(model.thermalFactor == 0 || model.thermalStale ? Theme.conflict : Theme.live)
            }
        }
    }

    @State private var confirmCalibration = false

    private var travelStatus: String {
        switch model.baseInfo.calibration {
        case 2: "Done"
        case 1: "Measuring…"
        case 3: "Failed"
        case 0: "Not done"
        default: "Unknown"
        }
    }

    @State private var confirmTravel = false

    /// The wall: the base stiffens sharply at about three quarters of its sensor range. Trim finds it in each
    /// direction and counts it as full deflection everywhere (plot, demos, MSFS).
    private var usableTravelRow: some View {
        let t = model.travel
        func pct(_ v: Double) -> String { "\(Int((v * 100).rounded()))%" }
        let detail = model.travelProgress != nil
            ? "Hands off. The motors push the stick out forward, back, left and right in turn and note where it stops."
            : t.isFull
            ? "The base gets stiff about three quarters of the way out, so games only see full deflection if you force the stick through. Find travel measures that point and counts it as full deflection, in Trim and in MSFS."
            : "Full deflection at forward \(pct(t.forward)) · back \(pct(t.back)) · left \(pct(t.left)) · right \(pct(t.right)) of the sensor's range. Pushing past that point stays at full."
        return HStack(spacing: 18) {
            RowText(title: "Usable travel", detail: detail)
            Spacer()
            if let p = model.travelProgress {
                VStack(alignment: .trailing, spacing: 6) {
                    ProgressView(value: p).tint(Theme.live).frame(width: 140)
                    Button("Stop") { model.cancelTravel() }.buttonStyle(.link).font(.system(size: 12))
                }
            } else {
                VStack(alignment: .trailing, spacing: 6) {
                    Button("Find travel…") { confirmTravel = true }
                        .controlSize(.large)
                        .disabled(!model.canFindTravel)
                    if !t.isFull {
                        Button("Use the whole range") { model.resetTravel() }
                            .buttonStyle(.link).font(.system(size: 12))
                    }
                }
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .background(Theme.plate)
        .confirmationDialog("Find the stick's usable travel?", isPresented: $confirmTravel) {
            Button("Find travel") { model.findTravel() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The motors will push the stick forward, back, left and right, one after another, for about 16 seconds. Let go of the stick and keep clear of its travel. This turns on Trim effects if they're off.")
        }
    }

    /// Motor temperature protection's limits. Trim only eases its own force; the base's settings stay as they are.
    private var thermalGroup: some View {
        let t = model.thermal
        func set(_ f: Double? = nil, _ h: Double? = nil, _ s: Double? = nil) {
            model.thermal = ThermalLimits(fullBelow: f ?? t.fullBelow, halfAt: h ?? t.halfAt, stopAt: s ?? t.stopAt)
        }
        func limit(_ title: String, _ detail: String, _ v: Double, _ range: ClosedRange<Double>, _ change: @escaping (Double) -> Void) -> some View {
            HStack(spacing: 18) {
                RowText(title: title, detail: detail)
                Spacer()
                Text("\(Int(v)) °C").font(Theme.mono(13, .semibold)).foregroundStyle(Theme.ink)
                Stepper(title, value: Binding(get: { v }, set: change), in: range, step: 1).labelsHidden()
            }
            .padding(.horizontal, 16).padding(.vertical, 13)
            .background(Theme.plate)
        }
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                SectionLabel(text: "Motor temperature")
                Spacer()
                Button("Defaults") { model.thermal = ThermalLimits(fullBelow: 45, halfAt: 55, stopAt: 60) }
                    .buttonStyle(.link).font(.system(size: 12))
            }
            VStack(spacing: 1) {
                limit("Full force up to", "Below this the motors get all of Trim's force.", t.fullBelow, 30...(t.halfAt - 1)) { set($0) }
                limit("Half force at", "Above full, Trim's force fades evenly to half here.", t.halfAt, (t.fullBelow + 1)...(t.stopAt - 1)) { set(nil, $0) }
                limit("Trim's force stops at", "Trim stops its own force until the base cools 2 °C below this. The base's own settings are never changed.",
                      t.stopAt, (t.halfAt + 1)...90) { set(nil, nil, $0) }
            }
            .background(Theme.ruleSoft)
            .clipShape(RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.ruleSoft))
        }
    }

    private var motorRow: some View {
        HStack(spacing: 18) {
            RowText(title: "Motor", detail: model.calibrationNote ?? "Smooths out notchy feel in the motors. Run it after changing the grip. The stick moves by itself for about a minute.")
            Spacer()
            if let p = model.calibrationProgress {
                VStack(alignment: .trailing, spacing: 6) {
                    ProgressView(value: Double(p), total: 100)
                        .tint(Theme.live)
                        .frame(width: 140)
                    Text("\(p)% · hands off").font(Theme.mono(11.5, .semibold)).foregroundStyle(Theme.live)
                }
            } else {
                Button("Calibrate…") { confirmCalibration = true }
                    .controlSize(.large)
                    .disabled(model.forceHalted)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .background(Theme.plate)
        .confirmationDialog("Calibrate the motor?", isPresented: $confirmCalibration) {
            Button("Start calibration") { model.calibrateMotor() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The stick will move by itself for about a minute. Let go of it and keep everything clear of its travel until Trim says it's done.")
        }
    }

    /// Shifter layout values 0–9 (base setting 0xD3), named as giantorth/AZOM's ab9-shifter.md lists them from PitHouse
    /// captures on an AB9. Only the AB9 is verified; on an AB6 these may do nothing.
    static let shifterLayouts = ["5+R, layout 1", "5+R, layout 2", "R+5", "R+6", "6+R, layout 1", "6+R, layout 2",
                                 "7+R, layout 1", "7+R, layout 2", "R+8", "Sequential"]

    @State private var showTwist = false
    @State private var confirmShifter = false

    /// Flight stick or gear shifter: MOZA's base work mode. In shifter mode the motors make the gates.
    private var modeGroup: some View {
        let shifter = model.base[.workMode] == 1
        return group("Mode") {
            HStack(spacing: 18) {
                RowText(title: "The base is a", detail: shifter
                        ? "Gear shifter: the motors make the gates and detents, and each gear shows up as a button. Switch back to Flight stick to fly."
                        : "Flight stick. Switch to Gear shifter for driving games; the base turns the stick into an H-pattern or sequential shifter.")
                Spacer()
                Picker("Mode", selection: Binding(get: { shifter ? 1 : 0 }, set: { v in
                    if v == 1 { confirmShifter = true } else { model.setBase(.workMode, 0) }
                })) {
                    Text("Flight stick").tag(0)
                    Text("Gear shifter").tag(1)
                }
                .pickerStyle(.segmented).labelsHidden().fixedSize()
            }
            .padding(.horizontal, 16).padding(.vertical, 13)
            .background(Theme.plate)
            .confirmationDialog("Turn the stick into a gear shifter?", isPresented: $confirmShifter) {
                Button("Switch to shifter") { model.setBase(.workMode, 1) }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("The base will start pulling the stick into gear gates. Keep a light hand on it as it changes. You can switch back here any time.")
            }
            if shifter {
                HStack(spacing: 18) {
                    RowText(title: "Layout", detail: "Names from MOZA's PitHouse, as recorded on an AB9; only the AB9 is verified, so try them and watch the Live page to see which button each gear sends.")
                    Spacer()
                    Picker("Layout", selection: Binding(get: { model.base[.shifterLayout] ?? 0 }, set: { model.setBase(.shifterLayout, $0) })) {
                        ForEach(Array(Self.shifterLayouts.enumerated()), id: \.offset) { Text($0.element).tag($0.offset) }
                    }
                    .labelsHidden().fixedSize()
                }
                .padding(.horizontal, 16).padding(.vertical, 13)
                .background(Theme.plate)
                if model.base[.shiftAssist] != nil {
                    row("Gear pull-in", "How strongly the stick is drawn into a gear once you're close.", .shiftAssist)
                }
                if model.base[.shiftResistance] != nil {
                    row("Gate resistance", "How hard it is to push out of a gear and across the gate.", .shiftResistance)
                }
            }
        }
    }

    private var twistRow: some View {
        HStack(spacing: 18) {
            RowText(title: "Twist", detail: "Fixes a twist that jitters at rest. You twist the grip both ways once; about 20 seconds.")
            Spacer()
            Button("Calibrate…") { model.twistCal = .idle; showTwist = true }
                .controlSize(.large)
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .background(Theme.plate)
        .sheet(isPresented: $showTwist) { TwistCalSheet(model: model) { showTwist = false } }
    }

    private var status: String {
        guard model.connected else { return "Connect the stick to change how it feels." }
        guard model.serialReady else { return "Reading the base's settings…" }
        var parts = ["Saved in the base, so it feels this way with or without Trim open"]
        let i = model.baseInfo
        var facts: [String] = []
        if !i.firmware.isEmpty { facts.append("Firmware \(i.firmware)") }
        if let t = i.mcuTemp { facts.append(String(format: "%.0f °C", t)) }
        switch i.calibration {
        case 2: facts.append("Calibrated")
        case 1: facts.append("Calibrating")
        case 3: facts.append("Calibration failed")
        case 0: facts.append("Not calibrated")
        default: break
        }
        if !facts.isEmpty { parts.append(facts.joined(separator: " · ")) }
        return parts.joined(separator: ". ")
    }

    @ViewBuilder private var restoreButton: some View {
        if model.baseChanged {
            Button("Restore previous") { model.restoreBase() }
                .buttonStyle(.link)
                .font(.system(size: 12))
                .help("Put back the values the base had before Trim changed them")
        }
    }

    private func group<T: View, C: View>(_ title: String, trailing: T = EmptyView(), @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                SectionLabel(text: title)
                Spacer()
                trailing
            }
            VStack(spacing: 1) { content() }
                .background(Theme.ruleSoft)
                .clipShape(RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.ruleSoft))
                .opacity(model.serialReady ? 1 : 0.5)
                .disabled(!model.serialReady)
        }
    }

    private func row(_ title: String, _ detail: String, _ p: BaseParam) -> some View {
        SettingRow(title: title, detail: detail, value: Binding(
            get: { Double(model.base[p] ?? 0) / 100 },
            set: { model.setBase(p, Int(($0 * 100).rounded())) }),
            changed: model.baseOriginal[p].map { $0 != model.base[p] } ?? false)
    }

    private func toggleRow(_ title: String, _ detail: String, _ p: BaseParam) -> some View {
        HStack(spacing: 18) {
            RowText(title: title, detail: detail)
            Spacer()
            Toggle(title, isOn: Binding(get: { (model.base[p] ?? 0) != 0 }, set: { model.setBase(p, $0 ? 1 : 0) }))
                .toggleStyle(.switch).labelsHidden().tint(Theme.live)
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .background(Theme.plate)
    }

    /// Trim's own force effects (the bump test now, sim telemetry later) go out as USB force-feedback
    /// effects; this switch and strength gate them.
    private var effectsRow: some View {
        HStack(alignment: .center, spacing: 18) {
            RowText(title: "Trim effects", detail: model.forceOn ? "On. Bump tests and, later, sim effects." : "Off. Turn on for bump tests and sim effects.")
            Slider(value: $model.feel.strength, in: 0...1)
                .tint(model.forceOn ? Theme.live : Theme.ink3)
                .disabled(!model.forceOn)
                .accessibilityLabel("Trim effects strength")
            Text(percent(model.feel.strength, signed: false))
                .font(Theme.mono(13, .semibold)).foregroundStyle(Theme.ink)
                .frame(width: 46, alignment: .trailing)
            Toggle("Trim effects", isOn: Binding(get: { model.forceOn }, set: { model.setForce($0) }))
                .toggleStyle(.switch).labelsHidden().tint(Theme.live)
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .background(Theme.plate)
    }
}

struct RowText: View {
    let title: String
    let detail: String
    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.system(size: 13, weight: .semibold)).foregroundStyle(Theme.ink)
            Text(detail).font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(width: 230, alignment: .leading)
    }
}

private struct SettingRow: View {
    let title: String
    let detail: String
    @Binding var value: Double
    let changed: Bool

    var body: some View {
        HStack(alignment: .center, spacing: 18) {
            RowText(title: title, detail: detail)
            Slider(value: $value, in: 0...1)
                .tint(Theme.live)
                .accessibilityLabel(title)
            Text(percent(value, signed: false))
                .font(Theme.mono(13, .semibold))
                .foregroundStyle(changed ? Theme.live : Theme.ink)
                .frame(width: 46, alignment: .trailing)
                .help(changed ? "Changed by Trim" : "")
        }
        .padding(.horizontal, 16).padding(.vertical, 13)
        .background(Theme.plate)
    }
}

/// Trim: where the stick rests. Trim's motors hold it there (a spring centred on the trim point), so the amber
/// dot glides to the ring. Needs Trim effects on.
private struct TrimPad: View {
    @Bindable var model: AppModel

    private var rest: CGPoint { CGPoint(x: model.feel.centerX, y: model.feel.centerY) }
    private var usable: Bool { model.forceOn && !model.forceHalted }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                SectionLabel(text: "Trim")
                Spacer()
                Button("Centre") { model.setTrim(x: 0, y: 0) }
                    .buttonStyle(.link)
                    .font(.system(size: 12))
                    .disabled(rest == .zero)
            }
            GeometryReader { g in
                let side = min(g.size.width, g.size.height)
                StickPlot(model: model, springCenter: rest, compact: true)
                    .frame(width: side, height: side)
                    .contentShape(Rectangle())
                    .gesture(DragGesture(minimumDistance: 0).onChanged { v in
                        let inset: CGFloat = 10
                        let w = side - inset * 2
                        model.setTrim(x: Double((v.location.x - inset) / w * 2 - 1),
                                      y: Double((v.location.y - inset) / w * 2 - 1))
                    })
                    .accessibilityLabel("Trim point")
            }
            .aspectRatio(1, contentMode: .fit)
            .opacity(usable ? 1 : 0.5)
            .disabled(!usable)
            Text(usable
                 ? "Click or drag to set where the stick rests. Trim's motors glide the stick there and hold it like a spring; the amber dot is where it really is."
                 : model.forceHalted ? "Force is stopped. Resume force to trim the stick." : "Turn on Trim effects to trim the stick: Trim's motors hold it where you set.")
                .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                .fixedSize(horizontal: false, vertical: true)

            SectionLabel(text: "Test pushes").padding(.top, 10)
            HStack(spacing: 8) {
                bump("Push", "arrow.up", 0, -1)
                bump("Pull", "arrow.down", 0, 1)
                bump("Left", "arrow.left", -1, 0)
                bump("Right", "arrow.right", 1, 0)
            }
            .disabled(!model.forceOn)
            Text(model.forceOn
                 ? "Each button gives one short push from the motors in that direction, to check force reaches every way. Keep a light hand on the stick."
                 : "Short pushes from the motors, to check force reaches every direction. Turn on Trim effects to try them.")
                .fixedSize(horizontal: false, vertical: true)
                .font(.system(size: 11.5)).foregroundStyle(Theme.ink4)
            Spacer(minLength: 0)
        }
        .padding(22)
    }

    private func bump(_ title: String, _ icon: String, _ x: Double, _ y: Double) -> some View {
        Button { model.pulse(x: x * 0.5, y: y * 0.5, ms: 180) } label: {
            Label(title, systemImage: icon).labelStyle(.titleAndIcon).frame(maxWidth: .infinity)
        }
        .controlSize(.large)
    }
}

/// The steps of a twist calibration, one at a time.
private struct TwistCalSheet: View {
    var model: AppModel
    var close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Calibrate twist").font(.system(size: 17, weight: .semibold)).foregroundStyle(Theme.ink)
            switch model.twistCal {
            case .idle:
                step("Let go of the grip completely and press Start. Trim measures twist at rest for 5 seconds; the grip takes its centre from this moment, so keep your hands off until it asks you to twist.")
                buttons(primary: "Start") { model.startTwistCal() }
            case .resting(let p):
                step("Hands off the grip…")
                meter(p, "Measuring twist at rest")
                buttons(primary: nil) {}
            case let .calibrating(lo, hi, now, rest):
                let range = hi > lo ? hi - lo : 0
                let centred = abs(now - rest) <= AppModel.centreTolerance
                let ready = range >= AppModel.twistMinSweep && centred
                step(range < AppModel.twistMinSweep
                     ? "Now hold the grip, thumb off the mini stick, and twist it fully left and fully right a couple of times."
                     : centred ? "Got the range. Let go of the grip and press Done."
                               : "Got the range. Let the grip come back to the middle and let go; Done appears when it's centred.")
                meter(min(1, Double(range) / 120), "Range so far: \(range) (full twist is about 120) · off centre \(now - rest)")
                buttons(primary: ready ? "Done" : nil) { model.finishTwistCal() }
            case .done(let text):
                step(text)
                HStack { Spacer(); Button("Close") { close() }.keyboardShortcut(.defaultAction) }
            case .failed(let text):
                step(text).foregroundStyle(Theme.conflict)
                buttons(primary: "Try again") { model.twistCal = .idle }
            }
        }
        .padding(24)
        .frame(width: 440)
        .background(Theme.ground)
    }

    private func step(_ t: String) -> some View {
        Text(t).font(.system(size: 13)).foregroundStyle(Theme.ink2).fixedSize(horizontal: false, vertical: true)
    }

    private func meter(_ v: Double, _ label: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            ProgressView(value: v).tint(Theme.live)
            Text(label).font(Theme.mono(11)).foregroundStyle(Theme.ink3)
        }
    }

    private func buttons(primary: String?, _ action: @escaping () -> Void) -> some View {
        HStack {
            Spacer()
            Button("Cancel") { model.cancelTwistCal(); close() }.keyboardShortcut(.cancelAction)
            if let primary { Button(primary, action: action).keyboardShortcut(.defaultAction) }
        }
    }
}
