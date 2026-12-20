import SwiftUI

/// The MHG grip (from the pilot's seat and from the right) and the AB6's top panel, drawn as line
/// schematics in the bay's graphite. Every control lights amber while it's held; the thumbstick and the
/// sliders move with the real axes; during the teach pass the control being asked for pulses.
struct StickMap: View {
    var model: AppModel
    /// Click a control on the drawing (Buttons page): the input's key.
    var onSelect: ((String) -> Void)? = nil
    /// The input selected on the Buttons page, outlined in ink.
    var selectedKey: String? = nil

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            TeachBar(model: model)
            TimelineView(.animation(minimumInterval: 1 / 30, paused: model.teachTarget == nil)) { tl in
                let pulse = 0.5 + 0.5 * sin(tl.date.timeIntervalSinceReferenceDate * 6)
                VStack(spacing: 10) {
                    HStack(alignment: .bottom, spacing: 6) {
                        FaceView(model: model, face: .front, size: CGSize(width: 200, height: 320), pulse: pulse,
                                 selectedKey: selectedKey, onSelect: onSelect)
                        FaceView(model: model, face: .side, size: CGSize(width: 130, height: 320), pulse: pulse,
                                 selectedKey: selectedKey, onSelect: onSelect)
                    }
                    .frame(maxHeight: 330)
                    HStack {
                        Text("Grip, from your seat").frame(maxWidth: .infinity)
                        Text("From the right").frame(width: 120)
                    }
                    .font(.system(size: 10.5)).foregroundStyle(Theme.ink4)
                    FaceView(model: model, face: .base, size: CGSize(width: 360, height: 170), pulse: pulse,
                             selectedKey: selectedKey, onSelect: onSelect)
                        .frame(maxHeight: 175)
                    Text("Base, from above (you sit at the bottom edge)")
                        .font(.system(size: 10.5)).foregroundStyle(Theme.ink4)
                }
            }
        }
    }
}

/// What's being asked for in the teach pass, or the button to start it.
private struct TeachBar: View {
    var model: AppModel

    var body: some View {
        if let target = model.teachTarget, model.teachOnly != nil {
            HStack(alignment: .center, spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(StickLayout.instruction(target))
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Theme.live)
                    Text(model.inputMap[target.key].map { "It's B\($0 + 1) now. The next button you press replaces that." }
                         ?? "The next button you press becomes \(StickLayout.label(target)).")
                        .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                }
                Spacer()
                Button("Cancel") { model.stopTeaching() }
                    .controlSize(.small)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(12)
            .background(Theme.rail, in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.live.opacity(0.6)))
        } else if let target = model.teachTarget, let i = model.teachIndex {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .firstTextBaseline) {
                    Text(StickLayout.instruction(target))
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(Theme.live)
                    Spacer()
                    Text("\(i + 1) of \(StickLayout.teachOrder.count)")
                        .font(Theme.mono(11.5)).foregroundStyle(Theme.ink3)
                }
                ProgressView(value: Double(i), total: Double(StickLayout.teachOrder.count)).tint(Theme.live)
                if let note = model.teachNote {
                    Text(note).font(.system(size: 11.5)).foregroundStyle(Theme.conflict)
                }
                HStack(spacing: 8) {
                    Button("Back") { model.backTeach() }.disabled(i == 0)
                    Button("Skip") { model.skipTeach() }
                        .help("This control isn't there or doesn't send a button")
                    Spacer()
                    Button("Stop") { model.stopTeaching() }
                }
                .controlSize(.small)
            }
            .padding(12)
            .background(Theme.rail, in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.live.opacity(0.6)))
        } else {
            HStack(alignment: .center, spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(model.inputMap.isEmpty ? "Teach Trim your stick" : "Your stick")
                        .font(.system(size: 13, weight: .semibold)).foregroundStyle(Theme.ink)
                    Text(model.teachNote ?? (model.inputMap.isEmpty
                         ? "MOZA doesn't say which button number each control is. Press each one when it lights; about a minute."
                         : "\(model.inputMap.count) of \(StickLayout.teachOrder.count) controls known. Click one on the drawing to reteach just that one."))
                        .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
                Button(model.inputMap.isEmpty ? "Start" : "Teach again") { model.startTeaching() }
                    .controlSize(model.inputMap.isEmpty ? .large : .small)
                    .disabled(!model.connected)
            }
        }
    }
}

/// One face of the hardware, drawn in its own design space and scaled to fit.
private struct FaceView: View {
    var model: AppModel
    let face: Face
    let size: CGSize
    let pulse: Double
    let selectedKey: String?
    let onSelect: ((String) -> Void)?

    var body: some View {
        Canvas { ctx, box in
            let k = min(box.width / size.width, box.height / size.height)
            let off = CGPoint(x: (box.width - size.width * k) / 2, y: (box.height - size.height * k) / 2)
            ctx.translateBy(x: off.x, y: off.y)
            ctx.scaleBy(x: k, y: k)
            drawBody(&ctx)
            for c in StickLayout.controls where c.face == face { drawControl(&ctx, c) }
        }
        .aspectRatio(size.width / size.height, contentMode: .fit)
        .background(GeometryReader { g in
            Color.clear
                .onAppear { viewWidth = g.size.width }
                .onChange(of: g.size.width) { _, w in viewWidth = w }
        })
        .contentShape(Rectangle())
        .onTapGesture(coordinateSpace: .local) { p in select(at: p) }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(face == .base ? "Base panel" : "Grip")
        .accessibilityValue(heldText)
    }

    private var heldText: String {
        let held = StickLayout.teachOrder.filter { model.isInputPressed($0.key) && StickLayout.control($0.control)?.face == face }
        return held.isEmpty ? "Nothing held" : held.map(StickLayout.label).joined(separator: ", ")
    }

    // MARK: - body outlines

    private func drawBody(_ ctx: inout GraphicsContext) {
        let fill = GraphicsContext.Shading.color(Theme.rail)
        let line = GraphicsContext.Shading.color(Theme.ink4)
        switch face {
        case .front:
            var grip = Path()
            grip.move(to: CGPoint(x: 64, y: 136))
            grip.addLine(to: CGPoint(x: 136, y: 136))
            grip.addCurve(to: CGPoint(x: 126, y: 288), control1: CGPoint(x: 146, y: 200), control2: CGPoint(x: 122, y: 240))
            grip.addLine(to: CGPoint(x: 74, y: 288))
            grip.addCurve(to: CGPoint(x: 64, y: 136), control1: CGPoint(x: 78, y: 240), control2: CGPoint(x: 54, y: 200))
            grip.closeSubpath()
            var wing = Path()
            wing.move(to: CGPoint(x: 66, y: 146))
            wing.addCurve(to: CGPoint(x: 16, y: 160), control1: CGPoint(x: 44, y: 144), control2: CGPoint(x: 22, y: 146))
            wing.addCurve(to: CGPoint(x: 64, y: 192), control1: CGPoint(x: 12, y: 178), control2: CGPoint(x: 40, y: 192))
            wing.closeSubpath()
            var head = Path()
            head.move(to: CGPoint(x: 28, y: 42))
            head.addCurve(to: CGPoint(x: 172, y: 42), control1: CGPoint(x: 60, y: 8), control2: CGPoint(x: 140, y: 8))
            head.addLine(to: CGPoint(x: 178, y: 100))
            head.addCurve(to: CGPoint(x: 150, y: 140), control1: CGPoint(x: 178, y: 126), control2: CGPoint(x: 166, y: 138))
            head.addLine(to: CGPoint(x: 50, y: 140))
            head.addCurve(to: CGPoint(x: 22, y: 100), control1: CGPoint(x: 34, y: 138), control2: CGPoint(x: 22, y: 126))
            head.closeSubpath()
            for p in [grip, wing, head] { ctx.fill(p, with: fill); ctx.stroke(p, with: line, lineWidth: 1.2) }
            collar(&ctx, x: 100)
            // status window: two LEDs
            let w = CGRect(x: 88, y: 24, width: 24, height: 10)
            ctx.fill(Path(roundedRect: w, cornerRadius: 3), with: .color(Theme.well))
            for x in [95.0, 105.0] {
                ctx.fill(Path(ellipseIn: CGRect(x: x - 2.5, y: 26.5, width: 5, height: 5)), with: .color(Theme.ok.opacity(0.8)))
            }
        case .side:
            var grip = Path()
            grip.move(to: CGPoint(x: 34, y: 116))
            grip.addLine(to: CGPoint(x: 94, y: 116))
            grip.addCurve(to: CGPoint(x: 86, y: 288), control1: CGPoint(x: 104, y: 190), control2: CGPoint(x: 82, y: 240))
            grip.addLine(to: CGPoint(x: 44, y: 288))
            grip.addCurve(to: CGPoint(x: 34, y: 116), control1: CGPoint(x: 46, y: 230), control2: CGPoint(x: 24, y: 180))
            grip.closeSubpath()
            var head = Path()
            head.move(to: CGPoint(x: 12, y: 44))
            head.addCurve(to: CGPoint(x: 122, y: 60), control1: CGPoint(x: 36, y: 10), control2: CGPoint(x: 110, y: 20))
            head.addCurve(to: CGPoint(x: 98, y: 120), control1: CGPoint(x: 130, y: 92), control2: CGPoint(x: 116, y: 114))
            head.addLine(to: CGPoint(x: 30, y: 122))
            head.addCurve(to: CGPoint(x: 12, y: 44), control1: CGPoint(x: 14, y: 112), control2: CGPoint(x: 6, y: 72))
            head.closeSubpath()
            for p in [grip, head] { ctx.fill(p, with: fill); ctx.stroke(p, with: line, lineWidth: 1.2) }
            collar(&ctx, x: 65)
            ctx.draw(Text("you").font(.system(size: 9)).foregroundColor(Theme.ink4), at: CGPoint(x: 8, y: 300))
        case .base:
            let plate = Path(roundedRect: CGRect(x: 6, y: 6, width: 348, height: 158), cornerRadius: 16)
            ctx.fill(plate, with: fill)
            ctx.stroke(plate, with: line, lineWidth: 1.2)
            let well = CGRect(x: 134, y: 34, width: 92, height: 92)
            ctx.fill(Path(ellipseIn: well), with: .color(Theme.well))
            for inset in [0.0, 10, 20] {
                ctx.stroke(Path(ellipseIn: well.insetBy(dx: inset, dy: inset)), with: .color(Theme.rule), lineWidth: 1)
            }
            // the stick, where it is
            let s = model.state
            let p = CGPoint(x: 180 + s.normalized(0) * 30, y: 80 + s.normalized(1) * 30)
            ctx.fill(Path(ellipseIn: CGRect(x: p.x - 9, y: p.y - 9, width: 18, height: 18)), with: .color(Theme.live))
            // sliders on your edge
            for (i, x) in [(6, 128.0), (7, 232.0)] {
                let slot = CGRect(x: x - 4, y: 112, width: 8, height: 44)
                ctx.fill(Path(roundedRect: slot, cornerRadius: 4), with: .color(Theme.well))
                let v = Double(s.axes[i]) / 65535
                let y = 154 - v * 40
                let live = model.axisIsLive(i)
                ctx.fill(Path(roundedRect: CGRect(x: x - 10, y: y - 5, width: 20, height: 10), cornerRadius: 2),
                         with: .color(live ? Theme.live : Theme.ink3))
            }
        }
    }

    private func collar(_ ctx: inout GraphicsContext, x: CGFloat) {
        let ring = Path(roundedRect: CGRect(x: x - 30, y: 286, width: 60, height: 12), cornerRadius: 3)
        let nut = Path(roundedRect: CGRect(x: x - 38, y: 298, width: 76, height: 16), cornerRadius: 4)
        for p in [ring, nut] {
            ctx.fill(p, with: .color(Theme.plate))
            ctx.stroke(p, with: .color(Theme.ink4), lineWidth: 1)
        }
    }

    // MARK: - controls

    private func key(_ c: PhysicalControl, _ part: String) -> String { part.isEmpty ? c.id : "\(c.id).\(part)" }

    private func state(_ c: PhysicalControl, _ part: String) -> (held: Bool, known: Bool, asked: Bool, selected: Bool) {
        let k = key(c, part)
        return (model.isInputPressed(k), model.inputMap[k] != nil, model.teachTarget?.key == k, selectedKey == k)
    }

    private func fillFor(_ st: (held: Bool, known: Bool, asked: Bool, selected: Bool), base: Color) -> GraphicsContext.Shading {
        .color(st.held ? Theme.live : base)
    }

    private func ring(_ ctx: inout GraphicsContext, _ p: Path, _ st: (held: Bool, known: Bool, asked: Bool, selected: Bool)) {
        if st.asked {
            ctx.stroke(p, with: .color(Theme.live.opacity(0.35 + 0.65 * pulse)), lineWidth: 3)
        } else if st.selected {
            ctx.stroke(p, with: .color(Theme.ink), lineWidth: 2)
        } else {
            ctx.stroke(p, with: .color(st.known ? Theme.ink3 : Theme.ink4), style: StrokeStyle(lineWidth: 1, dash: st.known ? [] : [2, 2]))
        }
    }

    private func drawControl(_ ctx: inout GraphicsContext, _ c: PhysicalControl) {
        let o = c.center
        switch c.shape {
        case .button, .mushroom:
            let st = state(c, "")
            let r: CGFloat = c.shape == .mushroom ? 11 : 9
            let p = Path(ellipseIn: CGRect(x: o.x - r, y: o.y - r, width: r * 2, height: r * 2))
            let base: Color = c.id == "launch" ? Color(hex: 0xB23A2E) : (c.id == "tgl" ? Color(hex: 0x3F8F4C) : Theme.plate)
            if st.held {
                var g = ctx
                g.addFilter(.shadow(color: Theme.live.opacity(0.8), radius: 6))
                g.fill(p, with: .color(Theme.live))
            } else {
                ctx.fill(p, with: .color(base))
            }
            ring(&ctx, p, st)
            legend(&ctx, c.legend, at: CGPoint(x: o.x, y: o.y - r - 7))
        case .hat5, .hat5Cross:
            let r: CGFloat = 9
            let push = state(c, "push")
            let p = Path(ellipseIn: CGRect(x: o.x - r, y: o.y - r, width: r * 2, height: r * 2))
            ctx.fill(p, with: fillFor(push, base: Theme.plate))
            if c.shape == .hat5Cross && !push.held {
                var cross = Path()
                cross.move(to: CGPoint(x: o.x - 5, y: o.y)); cross.addLine(to: CGPoint(x: o.x + 5, y: o.y))
                cross.move(to: CGPoint(x: o.x, y: o.y - 5)); cross.addLine(to: CGPoint(x: o.x, y: o.y + 5))
                ctx.stroke(cross, with: .color(Theme.ink3), lineWidth: 1.5)
            }
            ring(&ctx, p, push)
            for (i, dir) in StickLayout.directions(c).enumerated() where !dir.isEmpty {
                let st = state(c, dir)
                let a = Double(i) * .pi / 2 - .pi / 2
                let tip = CGPoint(x: o.x + cos(a) * (r + 9), y: o.y + sin(a) * (r + 9))
                let b1 = CGPoint(x: o.x + cos(a - 0.38) * (r + 3), y: o.y + sin(a - 0.38) * (r + 3))
                let b2 = CGPoint(x: o.x + cos(a + 0.38) * (r + 3), y: o.y + sin(a + 0.38) * (r + 3))
                var t = Path(); t.move(to: tip); t.addLine(to: b1); t.addLine(to: b2); t.closeSubpath()
                ctx.fill(t, with: st.held ? .color(Theme.live) : .color(st.known ? Theme.ink3 : Theme.rule))
                if st.asked { ctx.stroke(t, with: .color(Theme.live.opacity(0.35 + 0.65 * pulse)), lineWidth: 2.5) }
                if st.selected { ctx.stroke(t, with: .color(Theme.ink), lineWidth: 1.5) }
            }
            // DATA's legend is printed above it on the grip; the others below
            legend(&ctx, c.legend, at: CGPoint(x: o.x, y: c.id == "data" || c.id == "ctl" ? o.y - r - 17 : o.y + r + 16))
        case .lever3:
            for (i, dir) in ["up", "down"].enumerated() {
                let st = state(c, dir)
                let rect = CGRect(x: o.x - 6, y: o.y - 12 + CGFloat(i) * 12, width: 12, height: 11)
                let p = Path(roundedRect: rect, cornerRadius: 3)
                ctx.fill(p, with: fillFor(st, base: Theme.plate))
                ring(&ctx, p, st)
            }
            legend(&ctx, c.legend, at: CGPoint(x: o.x, y: o.y - 20))
        case .ministick:
            let st = state(c, "push")
            let well = Path(ellipseIn: CGRect(x: o.x - 18, y: o.y - 18, width: 36, height: 36))
            ctx.fill(well, with: .color(Theme.well))
            ring(&ctx, well, st)
            let s = model.state
            let p = CGPoint(x: o.x + s.normalized(3) * 10, y: o.y + s.normalized(4) * 10)
            let live = model.axisIsLive(3) || model.axisIsLive(4)
            ctx.fill(Path(ellipseIn: CGRect(x: p.x - 8, y: p.y - 8, width: 16, height: 16)),
                     with: .color(st.held || live && (abs(s.normalized(3)) > 0.08 || abs(s.normalized(4)) > 0.08) ? Theme.live : Theme.ink3))
            // its directions, when it sends them as buttons
            for (i, dir) in ["up", "right", "down", "left"].enumerated() {
                let d = state(c, dir)
                guard d.known || d.asked || d.selected else { continue }
                let a = Double(i) * .pi / 2 - .pi / 2
                let tip = CGPoint(x: o.x + cos(a) * 25, y: o.y + sin(a) * 25)
                let b1 = CGPoint(x: o.x + cos(a - 0.2) * 20, y: o.y + sin(a - 0.2) * 20)
                let b2 = CGPoint(x: o.x + cos(a + 0.2) * 20, y: o.y + sin(a + 0.2) * 20)
                var t = Path(); t.move(to: tip); t.addLine(to: b1); t.addLine(to: b2); t.closeSubpath()
                ctx.fill(t, with: .color(d.held ? Theme.live : Theme.ink3))
                if d.asked { ctx.stroke(t, with: .color(Theme.live.opacity(0.35 + 0.65 * pulse)), lineWidth: 2.5) }
                if d.selected { ctx.stroke(t, with: .color(Theme.ink), lineWidth: 1.5) }
            }
            legend(&ctx, c.legend, at: CGPoint(x: o.x, y: o.y + 31))
        case .trigger:
            let first = state(c, "1"), full = state(c, "2")
            var t = Path()
            t.move(to: CGPoint(x: o.x + 4, y: o.y - 26))
            t.addCurve(to: CGPoint(x: o.x + 8, y: o.y + 26), control1: CGPoint(x: o.x + 22, y: o.y - 12), control2: CGPoint(x: o.x + 22, y: o.y + 16))
            t.addLine(to: CGPoint(x: o.x - 2, y: o.y + 22))
            t.addCurve(to: CGPoint(x: o.x - 4, y: o.y - 22), control1: CGPoint(x: o.x + 8, y: o.y + 10), control2: CGPoint(x: o.x + 6, y: o.y - 10))
            t.closeSubpath()
            let held = first.held || full.held
            ctx.fill(t, with: .color(full.held ? Theme.live : (held ? Theme.live.opacity(0.6) : Color(hex: 0xB23A2E))))
            ring(&ctx, t, first.asked || full.asked ? (held, first.known, true, false) : (held, first.known && full.known, false, first.selected || full.selected))
            legend(&ctx, full.held ? "Trigger · 2" : (first.held ? "Trigger · 1" : "Trigger"), at: CGPoint(x: o.x - 22, y: o.y + 34))
        case .baseKey:
            let st = state(c, "")
            let rect = CGRect(x: o.x - 20, y: o.y - 10, width: 40, height: 20)
            let p = Path(roundedRect: rect, cornerRadius: 4)
            if st.held {
                var g = ctx
                g.addFilter(.shadow(color: Theme.live.opacity(0.8), radius: 6))
                g.fill(p, with: .color(Theme.live))
            } else {
                ctx.fill(p, with: .color(Theme.plate))
            }
            ring(&ctx, p, st)
            ctx.draw(Text(c.legend).font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .foregroundColor(st.held ? Theme.stripInk : Theme.ink2), at: o)
        case .slider:
            break
        }
    }

    private func legend(_ ctx: inout GraphicsContext, _ s: String, at p: CGPoint) {
        ctx.draw(Text(s).font(.system(size: 8.5, weight: .semibold, design: .monospaced)).foregroundColor(Theme.ink3), at: p)
    }

    // MARK: - picking

    private func select(at p: CGPoint) {
        guard let onSelect else { return }
        // undo the fit: the view has the face's aspect ratio, so the scale is uniform
        let k = size.width > 0 ? max(0.0001, viewWidth / size.width) : 1
        let d = CGPoint(x: p.x / k, y: p.y / k)
        let hits = StickLayout.controls.filter { $0.face == face }
            .map { ($0, hypot($0.center.x - d.x, $0.center.y - d.y)) }
            .filter { $0.1 < 30 }
            .sorted { $0.1 < $1.1 }
        guard let (c, dist) = hits.first else { return }
        var part = c.inputs.first ?? ""
        if c.shape == .hat5 || c.shape == .hat5Cross || c.shape == .ministick {
            if dist < (c.shape == .ministick ? 15 : 8) { part = "push" } else {
                let a = atan2(d.y - c.center.y, d.x - c.center.x)
                let i = Int(((a + .pi / 2) / (.pi / 2)).rounded())
                let dir = StickLayout.directions(c)[((i % 4) + 4) % 4]
                part = dir.isEmpty ? "push" : dir
            }
        } else if c.shape == .lever3 {
            part = d.y < c.center.y ? "up" : "down"
        } else if c.shape == .trigger {
            part = "1"
        }
        onSelect(part.isEmpty ? c.id : "\(c.id).\(part)")
    }

    @State private var viewWidth: CGFloat = 1
}
