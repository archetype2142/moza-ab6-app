import SwiftUI

/// Lights: the AB6's eight button lights and the MHG's two (the status light on top and the lit TGL button).
/// Every change goes straight to the hardware and stays there, with or without Trim running.
struct LightsView: View {
    var model: AppModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 26) {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Lights").font(.system(size: 22, weight: .semibold)).foregroundStyle(Theme.ink)
                    Text(model.lightsReady
                         ? "Changes go straight to the stick and stay there, even with Trim closed."
                         : (model.serialReady ? "Reading the lights…" : "Plug in the AB6 to set its lights."))
                        .font(.system(size: 12.5)).foregroundStyle(Theme.ink3)
                    if let note = model.lightNote {
                        Text(note).font(.system(size: 12)).foregroundStyle(Theme.conflict)
                    }
                }

                HStack(alignment: .top, spacing: 36) {
                    baseKeys
                    grip
                }
                .disabled(!model.lightsReady)
                .opacity(model.lightsReady ? 1 : 0.45)
            }
            .padding(28)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Theme.ground)
    }

    // MARK: - base

    private var baseKeys: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SectionLabel(text: "Base buttons")
                Spacer()
                ColorPicker(selection: Binding(get: { (model.keyColors.compactMap { $0 }.first ?? RGB(r: 255, g: 255, b: 255)).color },
                                               set: { model.setAllKeys(RGB($0)) }), supportsOpacity: false) {
                    Text("All").font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                }
            }
            // the AB6 from above, you at the bottom: 1–4 on the left, 5–8 on the right, 1 and 5 furthest away
            HStack(spacing: 0) {
                column(1...4)
                ZStack {
                    Circle().fill(Theme.well).frame(width: 96, height: 96)
                    Circle().strokeBorder(Theme.rule).frame(width: 96, height: 96)
                    Circle().fill(Theme.live).frame(width: 16, height: 16)
                }
                .frame(width: 150)
                column(5...8)
            }
            .padding(18)
            .background(RoundedRectangle(cornerRadius: 18).fill(Theme.rail))
            .overlay(RoundedRectangle(cornerRadius: 18).strokeBorder(Theme.rule))
            Text("Click a button's colour to change it.").font(.system(size: 11)).foregroundStyle(Theme.ink4)

            VStack(spacing: 1) {
                if model.rowsLinked {
                    rowControls(0, "All buttons")
                } else {
                    rowControls(0, "Buttons 1–4")
                    rowControls(1, "Buttons 5–8")
                }
            }
            .background(Theme.ruleSoft)
            .clipShape(RoundedRectangle(cornerRadius: 6))
            .padding(.top, 8)
            Toggle("Same effect on both rows, in step", isOn: Binding(get: { model.rowsLinked }, set: { model.setRowsLinked($0) }))
                .toggleStyle(.checkbox)
                .font(.system(size: 11.5))
                .foregroundStyle(Theme.ink3)

            HStack(spacing: 8) {
                SectionLabel(text: "When pressed")
                Spacer()
                Text("All").font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                Picker("All buttons on press", selection: Binding(
                    get: { allPressMode },
                    set: { v in model.setAllPressLights(mode: KeyPressLight.Mode(rawValue: v), color: allPressColor) })) {
                    if allPressMode == "mixed" { Text("Mixed").tag("mixed") }
                    Text("Nothing").tag("none")
                    Text("Light while held").tag("held")
                    Text("Switch on/off").tag("toggle")
                }
                .labelsHidden().pickerStyle(.menu).fixedSize()
                if allPressMode != "none" {
                    ColorPicker("All buttons press colour", selection: Binding(
                        get: { allPressColor.color },
                        set: { c in
                            for n in 1...8 { if var l = model.keyPressLights[n] { l.color = RGB(c); model.setPressLight(n, l) } }
                        }), supportsOpacity: false)
                        .labelsHidden()
                }
            }
            .padding(.top, 14)
            Text("Light while held: the button shows its press colour as long as you hold it. Switch on/off: each press flips it, handy for autopilot, gear or lights. Set a button's colour to black to keep it dark until pressed.")
                .font(.system(size: 11)).foregroundStyle(Theme.ink4)
                .fixedSize(horizontal: false, vertical: true)
            HStack(alignment: .top, spacing: 20) {
                pressColumn(1...4)
                pressColumn(5...8)
            }
            .padding(14)
            .background(RoundedRectangle(cornerRadius: 6).fill(Theme.plate))
        }
        .frame(width: 440)
    }

    /// "none", "held", "toggle" when every button agrees, otherwise "mixed".
    private var allPressMode: String {
        let modes = Set((1...8).map { model.keyPressLights[$0]?.mode.rawValue ?? "none" })
        return modes.count == 1 ? modes.first! : "mixed"
    }

    private var allPressColor: RGB {
        (1...8).compactMap { model.keyPressLights[$0]?.color }.first ?? RGB(r: 0, g: 255, b: 80)
    }

    private func rowControls(_ row: Int, _ title: String) -> some View {
        HStack(spacing: 12) {
            Text(title).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Theme.ink).frame(width: 86, alignment: .leading)
            Picker(title, selection: Binding(get: { model.rowEffects[row] ?? .steady }, set: { model.setRowEffect(row, $0) })) {
                ForEach(RowEffect.allCases) { Text($0.name).tag($0) }
            }
            .labelsHidden().pickerStyle(.menu).fixedSize()
            Slider(value: Binding(get: { Double(model.rowBrightness[row] ?? 15) }, set: { model.setRowBrightness(row, Int($0.rounded())) }),
                   in: 0...15, step: 1)
                .tint(Theme.live)
                .help("Brightness")
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
        .background(Theme.plate)
    }

    private func pressColumn(_ r: ClosedRange<Int>) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(r), id: \.self) { n in
                let l = model.keyPressLights[n]
                HStack(spacing: 8) {
                    Text("\(n)").font(Theme.mono(11, .semibold)).foregroundStyle(Theme.ink3).frame(width: 12)
                    Picker("Button \(n) on press", selection: Binding(
                        get: { l?.mode.rawValue ?? "none" },
                        set: { v in
                            let mode = KeyPressLight.Mode(rawValue: v)
                            model.setPressLight(n, mode.map { KeyPressLight(mode: $0, color: l?.color ?? RGB(r: 255, g: 255, b: 255)) })
                        })) {
                        Text("Nothing").tag("none")
                        Text("Light while held").tag("held")
                        Text("Switch on/off").tag("toggle")
                    }
                    .labelsHidden().pickerStyle(.menu).fixedSize()
                    if let l {
                        ColorPicker("Button \(n) press colour", selection: Binding(get: { l.color.color },
                                                                                  set: { var x = l; x.color = RGB($0); model.setPressLight(n, x) }),
                                    supportsOpacity: false)
                            .labelsHidden()
                        if l.mode == .toggle {
                            Circle().fill(model.keyToggled.contains(n) ? Theme.live : Theme.rule).frame(width: 7, height: 7)
                                .help(model.keyToggled.contains(n) ? "On" : "Off")
                        }
                    }
                }
                .frame(height: 24)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func column(_ r: ClosedRange<Int>) -> some View {
        VStack(spacing: 10) {
            ForEach(Array(r), id: \.self) { n in
                let c = model.keyColors[n - 1]
                HStack(spacing: 8) {
                    Text("\(n)").font(Theme.mono(11, .semibold)).foregroundStyle(Theme.ink3).frame(width: 12)
                    ColorPicker("Button \(n)", selection: Binding(get: { (c ?? RGB(r: 40, g: 40, b: 40)).color },
                                                               set: { model.setKeyColor(n, RGB($0)) }), supportsOpacity: false)
                        .labelsHidden()
                }
                .frame(height: 30)
            }
        }
        .frame(maxWidth: .infinity)
    }

    // MARK: - grip

    private var grip: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionLabel(text: "Grip")
            VStack(spacing: 1) {
                gripRow(0, "Status light", "The light on top of the grip.")
                gripRow(1, "TGL button", "The lit button on the grip's right side.")
            }
            .background(Theme.ruleSoft)
            .clipShape(RoundedRectangle(cornerRadius: 6))
        }
        .frame(maxWidth: 560)
    }

    @ViewBuilder
    private func gripRow(_ part: Int, _ title: String, _ detail: String) -> some View {
        if let l = model.gripLights[part] {
            VStack(alignment: .leading, spacing: 12) {
                HStack(alignment: .firstTextBaseline) {
                    RowText(title: title, detail: detail)
                    Spacer()
                    ColorPicker(title, selection: Binding(get: { l.color.color }, set: { var n = l; n.color = RGB($0); model.setGrip(part, n) }),
                                supportsOpacity: false)
                        .labelsHidden()
                }
                HStack(spacing: 14) {
                    Text("Brightness").font(.system(size: 12)).foregroundStyle(Theme.ink2).frame(width: 74, alignment: .leading)
                    Slider(value: Binding(get: { Double(l.brightness) }, set: { var n = l; n.brightness = Int($0.rounded()); model.setGrip(part, n) }),
                           in: 0...15, step: 1)
                        .tint(Theme.live)
                    Text("\(l.brightness)").font(Theme.mono(11.5)).foregroundStyle(Theme.ink).frame(width: 22, alignment: .trailing)
                }
                HStack(spacing: 14) {
                    Text("Effect").font(.system(size: 12)).foregroundStyle(Theme.ink2).frame(width: 74, alignment: .leading)
                    Picker("Effect", selection: Binding(get: { l.effect }, set: { var n = l; n.effect = $0; model.setGrip(part, n) })) {
                        Text("Off").tag(0); Text("Steady").tag(1); Text("Breathing").tag(2); Text("Strobe").tag(3)
                    }
                    .labelsHidden().pickerStyle(.menu).fixedSize()
                    Spacer()
                    Text("Set by").font(.system(size: 12)).foregroundStyle(Theme.ink2)
                    Picker("Set by", selection: Binding(get: { l.source }, set: { var n = l; n.source = $0; model.setGrip(part, n) })) {
                        Text("You").tag(0); Text("Games").tag(1); Text("The stick").tag(2)
                    }
                    .labelsHidden().pickerStyle(.menu).fixedSize()
                    .help("You: always your colour. Games: a game's telemetry can change it. The stick: shows the stick's own state.")
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 14)
            .background(Theme.plate)
        } else {
            HStack { RowText(title: title, detail: "Didn't answer."); Spacer() }
                .padding(.horizontal, 16).padding(.vertical, 14)
                .background(Theme.plate)
        }
    }
}
