import AppKit
import SwiftUI

/// Buttons: the rack for one profile on the left; what the selected button does on the right.
/// Pressing a button on the stick selects its strip.
struct ButtonsView: View {
    @Bindable var model: AppModel
    @AppStorage("trim.buttonsShowStick") private var showStick = false

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            VStack(alignment: .leading, spacing: 12) {
                ProfileBar(model: model)
                if !model.hasAccessibility && profileUsesEvents {
                    PermissionNote()
                }
                RackModePicker(showStick: $showStick)
                if showStick {
                    ScrollView {
                        StickMap(model: model, onSelect: { key in
                            if let n = model.inputMap[key], model.selectedControl != n { model.selectedControl = n }
                            else { model.teachOne(key) }   // unknown, or clicked again: learn it
                        }, selectedKey: model.selectedControl.flatMap { model.input(forButton: $0)?.key })
                        .frame(maxWidth: 420)
                    }
                } else {
                    rack
                }
            }
            .padding(EdgeInsets(top: 22, leading: 22, bottom: 22, trailing: 22))
            .frame(minWidth: 420, maxWidth: .infinity)

            Rectangle().fill(Theme.ruleSoft).frame(width: 1)

            Group {
                if let id = model.selectedControl {
                    Inspector(model: model, control: id).id(id)
                } else {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("Press a button on the stick")
                            .font(.system(size: 15, weight: .semibold)).foregroundStyle(Theme.ink)
                        Text("Its strip lights up and opens here. Or click a strip.")
                            .font(.system(size: 12.5)).foregroundStyle(Theme.ink3)
                    }
                    .padding(26)
                }
            }
            .frame(width: 400, alignment: .topLeading)
            .frame(maxHeight: .infinity, alignment: .topLeading)
        }
        .background(Theme.ground)
        .onAppear {
            if model.editingProfileID == nil { model.editingProfileID = model.activeProfile.id }
            model.pressedNow = { [weak model] id in model?.selectedControl = id }
        }
        .onDisappear { model.pressedNow = nil }
    }

    private var profile: Profile { model.profiles[model.editingIndex] }

    private var profileUsesEvents: Bool { model.profiles.contains { $0.bindings.values.contains { $0 != .joystick } } }

    /// Controls bound to the same key in this profile.
    private var clashes: Set<Int> {
        var seen: [KeyCombo: [Int]] = [:]
        for (id, a) in profile.bindings { if case .key(let k) = a { seen[k, default: []].append(id) } }
        return Set(seen.values.filter { $0.count > 1 }.flatMap { $0 })
    }

    private var rack: some View {
        Group {
            if model.knownButtons.isEmpty {
                EmptyRack(connected: model.connected)
                Spacer()
            } else {
                ScrollView {
                    LazyVStack(spacing: 4) {
                        ForEach(model.knownButtons, id: \.self) { n in
                            StripView(code: Control.code(n), name: model.name(ofButton: n),
                                      action: model.action(for: n, in: profile), pressed: model.isPressed(n),
                                      selected: model.selectedControl == n, clash: clashes.contains(n))
                                .contentShape(Rectangle())
                                .onTapGesture { model.selectedControl = n }
                        }
                    }
                    .padding(.vertical, 10)
                    .padding(.leading, 26).padding(.trailing, 10)
                    .animation(.spring(response: 0.18, dampingFraction: 0.78), value: model.state.buttons.0)
                    .animation(.spring(response: 0.18, dampingFraction: 0.78), value: model.state.buttons.1)
                    .animation(.spring(response: 0.18, dampingFraction: 0.78), value: model.state.hat)
                }
                .background(Theme.well)
                .clipShape(RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.ruleSoft))
                Legend()
            }
        }
    }
}

private struct Legend: View {
    var body: some View {
        HStack(spacing: 14) {
            item(nil, "Joystick")
            item(Theme.stripKey, "Key")
            item(Theme.stripMouse, "Mouse")
            item(Theme.stripMacro, "Macro")
            item(Theme.live, "Held")
            Spacer()
        }
        .font(.system(size: 11))
        .foregroundStyle(Theme.ink3)
    }

    private func item(_ c: Color?, _ t: String) -> some View {
        HStack(spacing: 5) {
            RoundedRectangle(cornerRadius: 2)
                .fill(c ?? .clear)
                .overlay(RoundedRectangle(cornerRadius: 2).strokeBorder(c == nil ? Theme.ink3 : .clear, style: StrokeStyle(lineWidth: 1, dash: [2, 2])))
                .frame(width: 12, height: 10)
            Text(t)
        }
    }
}

/// Which profile is being edited, which one is in charge, and adding one for an app.
private struct ProfileBar: View {
    @Bindable var model: AppModel

    var body: some View {
        HStack(spacing: 10) {
            Picker("Profile", selection: Binding(get: { model.profiles[model.editingIndex].id }, set: { model.editingProfileID = $0 })) {
                ForEach(model.profiles) { p in
                    Text(p.apps.isEmpty ? "Everywhere" : p.name).tag(p.id)
                }
            }
            .labelsHidden()
            .fixedSize()

            Menu {
                if let id = model.lastAppID, let name = model.lastAppName {
                    Button("\(name) (last used)") { model.addProfile(forApp: id, name: name) }
                    Divider()
                }
                ForEach(runningApps, id: \.0) { app in
                    Button(app.1) { model.addProfile(forApp: app.0, name: app.1) }
                }
            } label: {
                Label("Profile for an app", systemImage: "plus")
            }
            .menuStyle(.borderlessButton)
            .fixedSize()

            if model.editingIndex > 0 {
                Button(role: .destructive) { model.deleteProfile(model.profiles[model.editingIndex].id) } label: {
                    Image(systemName: "trash")
                }
                .buttonStyle(.borderless)
                .help("Delete this profile")
            }
            Spacer()
            Text(activeText)
                .font(.system(size: 11.5))
                .foregroundStyle(Theme.ink3)
                .lineLimit(1)
        }
    }

    private var activeText: String {
        let editing = model.profiles[model.editingIndex]
        if editing.id == model.activeProfile.id { return "In charge now" }
        return editing.apps.isEmpty ? "Used when no app profile matches" : "Used when \(editing.name) is in front; falls back to Everywhere"
    }

    private var runningApps: [(String, String)] {
        NSWorkspace.shared.runningApplications
            .filter { $0.activationPolicy == .regular && $0.bundleIdentifier != Bundle.main.bundleIdentifier }
            .compactMap { a in a.bundleIdentifier.map { ($0, a.localizedName ?? $0) } }
            .sorted { $0.1.localizedCaseInsensitiveCompare($1.1) == .orderedAscending }
    }
}

private struct PermissionNote: View {
    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "lock")
                .foregroundStyle(Theme.live)
            VStack(alignment: .leading, spacing: 2) {
                Text("Keys and clicks need Accessibility access")
                    .font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Theme.ink)
                Text("macOS asks once. Turn Trim on in System Settings › Privacy & Security › Accessibility.")
                    .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
            }
            Spacer()
            Button("Allow…") { BindingEngine.askPermission() }
        }
        .padding(12)
        .background(Theme.rail, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule))
    }
}

/// What one control does in the profile being edited.
private struct Inspector: View {
    @Bindable var model: AppModel
    let control: Int
    @State private var name = ""

    private var profile: Profile { model.profiles[model.editingIndex] }
    private var action: ButtonAction { model.action(for: control, in: profile) }
    private var inherited: Bool { !profile.apps.isEmpty && profile.bindings[control] == nil && model.profiles[0].bindings[control] != nil }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    Text(Control.code(control))
                        .font(Theme.mono(20, .bold))
                        .foregroundStyle(model.isPressed(control) ? Theme.live : Theme.ink)
                    TextField(Control.name(control), text: $name)
                        .textFieldStyle(.plain)
                        .font(.system(size: 17, weight: .semibold))
                        .foregroundStyle(Theme.ink)
                        .onSubmit { model.buttonNames[control] = name.trimmingCharacters(in: .whitespaces) }
                        .onChange(of: name) { _, v in model.buttonNames[control] = v.trimmingCharacters(in: .whitespaces) }
                    Spacer()
                    if let input = model.input(forButton: control) {
                        Button("Reteach") { model.teachOne(input.key) }
                            .controlSize(.small)
                            .help("Press the right control next and \(StickLayout.label(input)) moves to it")
                    }
                    if model.isPressed(control) {
                        Text("Held").font(Theme.mono(11, .semibold)).foregroundStyle(Theme.stripInk)
                            .padding(.horizontal, 7).padding(.vertical, 3)
                            .background(Theme.live, in: RoundedRectangle(cornerRadius: 3))
                    }
                }

                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: profile.apps.isEmpty ? "Does, everywhere" : "Does, in \(profile.name)")
                    KindPicker(selected: action.kind) { setKind($0) }
                    if inherited {
                        Text("Same as Everywhere. A change here applies to \(profile.name) only.")
                            .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                    }
                }

                switch action {
                case .joystick:
                    Text("Trim leaves this button alone. Games that read the stick directly see it as joystick button \(control < Control.hatBase ? "\(control + 1)" : "hat \(hatWords(control - Control.hatBase).lowercased())").")
                        .font(.system(size: 12.5)).foregroundStyle(Theme.ink3)
                        .fixedSize(horizontal: false, vertical: true)
                case .key(let k):
                    VStack(alignment: .leading, spacing: 8) {
                        KeyRecorder(combo: k) { model.setAction(.key($0), for: control) }
                        Text("Held down for as long as you hold the button.")
                            .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                    }
                case .mouse(let m):
                    Picker("Mouse", selection: Binding(get: { m }, set: { model.setAction(.mouse($0), for: control) })) {
                        ForEach(MouseAction.allCases, id: \.self) { Text($0.title).tag($0) }
                    }
                    .pickerStyle(.radioGroup)
                    .labelsHidden()
                case .macro(let steps):
                    MacroEditor(steps: steps) { model.setAction(.macro($0), for: control) }
                case .sim(let event, let value):
                    VStack(alignment: .leading, spacing: 8) {
                        Picker("Event", selection: Binding(get: { event }, set: { model.setAction(.sim($0, value), for: control) })) {
                            ForEach(model.simEvents.contains(event) ? model.simEvents : [event] + model.simEvents, id: \.self) {
                                Text($0).font(Theme.mono(12)).tag($0)
                            }
                        }
                        .frame(maxWidth: 320)
                        if event.hasSuffix("_SET") || event.hasSuffix("_SET_HZ") || event.hasSuffix("_ENGLISH") || event == "FUELSYSTEM_PUMP_TOGGLE" {
                            TextField("Value", value: Binding(get: { value }, set: { model.setAction(.sim(event, $0), for: control) }), format: .number)
                                .frame(width: 120)
                        }
                        Text("Sent to the sim on each press, through PC Viewer. Games still see the button too.")
                            .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            .padding(24)
        }
        .onAppear { name = model.name(ofButton: control) }
    }

    private func setKind(_ k: ActionKind) {
        switch k {
        case .joystick: model.setAction(.joystick, for: control)
        case .key: model.setAction(.key(KeyCombo(keyCode: 49, modifiers: 0, label: "Space")), for: control)
        case .mouse: model.setAction(.mouse(.left), for: control)
        case .macro: model.setAction(.macro([]), for: control)
        case .sim: model.setAction(.sim(model.simEvents.first ?? "AP_MASTER", 0), for: control)
        }
    }
}

/// Click, then press a key (with any modifiers). Esc cancels.
struct KeyRecorder: View {
    let combo: KeyCombo?
    var prompt = "Press a key…"
    let onRecord: (KeyCombo) -> Void
    @State private var recording = false
    @State private var monitor: Any?

    var body: some View {
        Button {
            recording ? stop() : start()
        } label: {
            HStack {
                Text(recording ? prompt : (combo?.display ?? "Record a key"))
                    .font(Theme.mono(15, .semibold))
                    .foregroundStyle(recording ? Theme.live : Theme.stripInk)
                Spacer()
                Text(recording ? "Esc to cancel" : "Change")
                    .font(.system(size: 11.5))
                    .foregroundStyle(recording ? Theme.ink3 : Theme.stripInk.opacity(0.6))
            }
            .padding(.horizontal, 14)
            .frame(height: 40)
            .background(RoundedRectangle(cornerRadius: 4).fill(recording ? Theme.rail : Theme.stripKey))
            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(recording ? Theme.live : .clear, lineWidth: 1.5))
        }
        .buttonStyle(.plain)
        .onDisappear(perform: stop)
    }

    private func start() {
        recording = true
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { e in
            if e.keyCode == 53 && e.modifierFlags.intersection(.deviceIndependentFlagsMask).isEmpty { stop(); return nil }
            onRecord(KeyNames.combo(from: e))
            stop()
            return nil
        }
    }

    private func stop() {
        recording = false
        if let m = monitor { NSEvent.removeMonitor(m); monitor = nil }
    }
}

/// A macro as a timeline: each step is a block whose length is how long the key is held, followed by a
/// gap as long as the pause. Timing is read from the picture, not typed.
private struct MacroEditor: View {
    let steps: [MacroStep]
    let onChange: ([MacroStep]) -> Void

    private var total: Int { steps.reduce(0) { $0 + $1.holdMS + $1.gapMS } }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !steps.isEmpty {
                timeline
                ForEach(Array(steps.enumerated()), id: \.element.id) { i, st in
                    HStack(spacing: 10) {
                        Text("\(i + 1)").font(Theme.mono(11)).foregroundStyle(Theme.ink3).frame(width: 16)
                        KeyRecorder(combo: st.key) { k in var s = steps; s[i].key = k; onChange(s) }
                            .frame(width: 130)
                        Stepper(value: Binding(get: { st.holdMS }, set: { v in var s = steps; s[i].holdMS = v; onChange(s) }), in: 10...2000, step: 10) {
                            Text("hold \(st.holdMS) ms").font(Theme.mono(11)).foregroundStyle(Theme.ink2)
                        }
                        Stepper(value: Binding(get: { st.gapMS }, set: { v in var s = steps; s[i].gapMS = v; onChange(s) }), in: 0...5000, step: 10) {
                            Text("wait \(st.gapMS) ms").font(Theme.mono(11)).foregroundStyle(Theme.ink2)
                        }
                        Button { var s = steps; s.remove(at: i); onChange(s) } label: { Image(systemName: "minus.circle") }
                            .buttonStyle(.borderless)
                            .help("Remove step")
                    }
                }
            } else {
                Text("A macro presses keys one after another when you press the button.")
                    .font(.system(size: 12.5)).foregroundStyle(Theme.ink3)
            }
            KeyRecorder(combo: nil, prompt: "Press the next key…") { k in
                onChange(steps + [MacroStep(key: k)])
            }
            .overlay(alignment: .leading) { EmptyView() }
            Text(steps.isEmpty ? "Record the first key." : "Record another key to add a step. Plays once per press, \(total) ms in all.")
                .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
        }
    }

    private var timeline: some View {
        GeometryReader { g in
            let scale = g.size.width / CGFloat(max(total, 1))
            HStack(spacing: 0) {
                ForEach(steps) { st in
                    Text(st.key.display)
                        .font(Theme.mono(10.5, .semibold))
                        .foregroundStyle(Theme.stripInk)
                        .lineLimit(1)
                        .frame(width: max(2, CGFloat(st.holdMS) * scale), height: 22)
                        .background(Theme.stripMacro, in: RoundedRectangle(cornerRadius: 2))
                    Rectangle().fill(Theme.rule).frame(width: CGFloat(st.gapMS) * scale, height: 1)
                }
            }
            .frame(maxHeight: .infinity, alignment: .center)
        }
        .frame(height: 26)
        .accessibilityLabel("Macro timeline")
    }
}

/// The four kinds of action as a row of small strips: the chosen one is filled in its own strip colour.
private struct KindPicker: View {
    let selected: ActionKind
    let onPick: (ActionKind) -> Void

    var body: some View {
        HStack(spacing: 6) {
            ForEach(ActionKind.allCases) { k in
                let on = k == selected
                Button { if !on { onPick(k) } } label: {
                    Text(k.title)
                        .font(.system(size: 12.5, weight: on ? .semibold : .regular))
                        .foregroundStyle(on ? Theme.stripInk : Theme.ink2)
                        .frame(maxWidth: .infinity)
                        .frame(height: 30)
                        .background(RoundedRectangle(cornerRadius: 3).fill(on ? k.stripColor : Theme.rail))
                        .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(on ? .clear : Theme.rule,
                                 style: StrokeStyle(lineWidth: 1, dash: k == .joystick ? [4, 3] : [])))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}
