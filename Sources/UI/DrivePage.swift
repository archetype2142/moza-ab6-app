import TrimCore
import SwiftUI

/// Practice, driving: the base as a gear shifter in a small car. A dusk road, a tachometer with shift lights, and
/// the engine, road and gearbox coming up through the lever.
struct DrivePage: View {
    @Bindable var model: AppModel
    private var drv: DriveController { model.driver }
    @FocusState private var focused: Bool
    @State private var toast: (text: String, bad: Bool, at: Date)?
    @State private var seen = (shift: UInt32(0), event: UInt32(0))
    @State private var confirmStick = false
    static let layoutNames = ["5+R, layout 1", "5+R, layout 2", "R+5", "R+6", "6+R, layout 1", "6+R, layout 2", "7+R, layout 1", "7+R, layout 2", "R+8"]

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                scene
                captionBar
            }
            Rectangle().fill(Theme.rule).frame(width: 1)
            rail.frame(width: 312)
        }
        .background(Theme.ground)
        .onDisappear { drv.stop() }
        .onChange(of: model.drive?.shiftSeq ?? 0) { _, n in
            guard n != seen.shift, let d = model.drive else { return }
            seen.shift = n
            if !d.shiftNote.isEmpty { toast = (d.shiftNote, d.shiftQuality < 0.5, Date()) }
        }
        .onChange(of: model.drive?.eventSeq ?? 0) { _, n in
            guard n != seen.event, let d = model.drive else { return }
            seen.event = n
            if !d.event.isEmpty { toast = (d.event, true, Date()) }
        }
    }

    // MARK: - the scene

    private var scene: some View {
        TimelineView(.animation) { tl in
            let d = model.drive
            ZStack {
                Canvas { c, size in RoadPainter(drive: d, t: tl.date.timeIntervalSinceReferenceDate).draw(&c, size) }
                VStack {
                    HStack(alignment: .top) {
                        runReadout(d)
                        Spacer()
                        if let toast, Date().timeIntervalSince(toast.at) < 2.6 {
                            Text(toast.text)
                                .font(.system(size: 13.5, weight: .medium))
                                .foregroundStyle(toast.bad ? Theme.conflict : Theme.ink)
                                .padding(.horizontal, 14).padding(.vertical, 8)
                                .background(Theme.ground.opacity(0.82), in: RoundedRectangle(cornerRadius: 8))
                                .opacity(min(1, 2.6 - Date().timeIntervalSince(toast.at)))
                                .transition(.opacity)
                        }
                        Spacer()
                        Color.clear.frame(width: 120, height: 1)
                    }
                    .padding(18)
                    Spacer()
                    if let d {
                        Cluster(drive: d, t: tl.date.timeIntervalSinceReferenceDate)
                            .frame(width: 300, height: 230)
                            .padding(.bottom, 14)
                    }
                }
            }
        }
        .clipped()
        .background(Theme.well)
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(phases: [.down, .up, .repeat]) { press in key(press) }
        .onTapGesture { focused = true }
        .onAppear { focused = true }
        .accessibilityLabel("Road view")
        .accessibilityValue(model.drive.map { "\(Int($0.speedKmh)) km/h, \(Int($0.rpm)) rpm, gear \(gearLabel(Int($0.gear)))" } ?? "Not driving")
    }

    private func runReadout(_ d: TrimCore.DriveView?) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("0–100 km/h").font(.system(size: 11, weight: .semibold)).foregroundStyle(Theme.ink3)
            Text(seconds(d?.runTime ?? d?.last0100))
                .font(Theme.mono(26, .semibold))
                .foregroundStyle(d?.runTime != nil ? Theme.live : Theme.ink)
                .monospacedDigit()
            if let b = d?.best0100 ?? model.drive?.best0100 {
                Text("best \(seconds(b))").font(Theme.mono(11)).foregroundStyle(Theme.ink3)
            }
        }
        .opacity(d == nil ? 0 : 1)
    }

    private func seconds(_ s: Double?) -> String { s.map { String(format: "%.2f s", $0) } ?? "–" }

    private func key(_ press: KeyPress) -> KeyPress.Result {
        guard drv.running else { return .ignored }
        let down = press.phase != .up
        let ch = press.characters.lowercased()
        switch true {
        case press.key == .upArrow || ch == "w": drv.gas = down
        case press.key == .downArrow || ch == "s": drv.brakeKey = down
        case press.key == .space: drv.clutchKey = down
        case ch == "e": if press.phase == .down { drv.turnKey() }
        case ch == "r": if press.phase == .down { drv.resetCar() }
        default: return .ignored
        }
        return .handled
    }

    // MARK: - caption

    private var captionBar: some View {
        HStack(alignment: .center, spacing: 18) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Drive")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(drv.running ? Theme.live : Theme.ink3)
                Text(statusLine)
                    .font(.system(size: 15)).foregroundStyle(Theme.ink)
                    .lineLimit(2).fixedSize(horizontal: false, vertical: true)
                    .animation(.easeOut(duration: 0.2), value: statusLine)
            }
            Spacer(minLength: 12)
            Button { drv.soundOn.toggle() } label: {
                Image(systemName: drv.soundOn ? "speaker.wave.2.fill" : "speaker.slash.fill").frame(width: 18)
            }
            .buttonStyle(.borderless)
            .foregroundStyle(drv.soundOn ? Theme.ink2 : Theme.ink4)
            .help(drv.soundOn ? "Engine sound on" : "Engine sound off")
            .accessibilityLabel(drv.soundOn ? "Turn engine sound off" : "Turn engine sound on")
            if drv.running {
                Button("Reset car") { drv.resetCar() }
                    .help("Put the car back at rest, engine off (R)")
                Button("Stop") { drv.stop() }
                    .keyboardShortcut(.cancelAction)
                    .controlSize(.large)
            } else {
                Button { drv.start(); focused = true } label: { Text("Start").frame(minWidth: 64) }
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(.borderedProminent)
                    .tint(Theme.live)
                    .foregroundStyle(Theme.stripInk)
                    .controlSize(.large)
                    .disabled(!model.connected)
            }
        }
        .padding(.horizontal, 22).padding(.vertical, 14)
        .background(Theme.rail)
    }

    private var statusLine: String {
        if !model.connected { return "The base isn't connected. Plug it in to drive." }
        if model.shifter != nil && !drv.running { return "The base's own gate won't let you feel the car. Use Trim's gate on the right, or press Start to drive without the shakes." }
        if model.forceHalted { return "Force is stopped, so you'll drive but not feel the car. Resume force in the toolbar." }
        guard drv.running, let d = model.drive else {
            return model.virtualGate != nil
                ? "Press Start. Then push the stick through the notch into first and give it throttle with W or ↑."
                : "Press Start. Then shift into first and give it some throttle with W or ↑."
        }
        if d.cranking { return "Starting…" }
        if !d.engineOn { return "Engine off. Press E to start it, in neutral or with the clutch down." }
        if d.grinding { return drv.autoClutch ? "That gear won't go in at this speed." : "Clutch down (space) to get that gear in." }
        if d.limiter { return "On the limiter. Shift up." }
        if d.gear == 0 && d.speedKmh < 1 { return "In neutral. Shift into first to pull away." }
        if d.shiftLight > 0.85 { return "Shift now." }
        return String(format: "%.0f km/h in %@.", d.speedKmh, d.gear < 0 ? "reverse" : d.gear == 0 ? "neutral" : "gear \(d.gear)")
    }

    // MARK: - rail

    private var rail: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                PracticeSwitch(model: model)

                VStack(alignment: .leading, spacing: 10) {
                    SectionLabel(text: "Your shifter")
                    if let sh = model.virtualGate {
                        ShiftGate(model: model, shifter: sh, compact: true)
                            .frame(height: 170)
                        Picker("Layout", selection: Binding(get: { Int(sh.layout) }, set: { model.setDriveGateLayout($0) })) {
                            ForEach(0..<9, id: \.self) { i in Text(Self.layoutNames[i]).tag(i) }
                        }
                        .labelsHidden()
                        Text("Trim makes this gate with force: push through the notch and the gear clicks in. Every shake reaches the lever, like the storm.")
                            .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                            .fixedSize(horizontal: false, vertical: true)
                    } else if let sh = model.shifter {
                        ShiftGate(model: model, shifter: sh, compact: true)
                            .frame(height: 170)
                        Text("\(sh.layoutName): the base's own gate. In this mode the base ignores Trim's force, so the car's shakes can't reach the lever.")
                            .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                            .fixedSize(horizontal: false, vertical: true)
                        Button("Use Trim's gate instead") { confirmStick = true }
                            .controlSize(.large)
                            .disabled(!model.serialReady)
                            .confirmationDialog("Switch the base back to stick mode?", isPresented: $confirmStick) {
                                Button("Use Trim's gate") { model.setBase(.workMode, 0) }
                                Button("Cancel", role: .cancel) {}
                            } message: {
                                Text("The base lets go of its gear gates and Trim draws an H-pattern with force instead, so you feel the engine, road and every bad shift. Keep a light hand on the stick as it changes.")
                            }
                    } else {
                        Text("Connect the base to drive.")
                            .font(.system(size: 12)).foregroundStyle(Theme.ink2)
                    }
                }

                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: "Clutch")
                    Picker("Clutch", selection: Binding(get: { drv.autoClutch }, set: { drv.autoClutch = $0 })) {
                        Text("Automatic").tag(true)
                        Text("Pedal (space)").tag(false)
                    }
                    .pickerStyle(.segmented).labelsHidden()
                    Text(drv.autoClutch
                         ? "The car works the clutch and matches the revs: just shift."
                         : "Hold space to press the clutch. Shift without it and the gear grinds; let it out too fast at low revs and it stalls.")
                        .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                        .fixedSize(horizontal: false, vertical: true)
                }

                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: "Throttle")
                    Picker("Throttle", selection: Binding(get: { drv.throttleSource }, set: { drv.throttleSource = $0 })) {
                        ForEach(DriveController.ThrottleSource.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented).labelsHidden()
                    Text(drv.throttleSource == .keys
                         ? "W or ↑ for throttle, S or ↓ to brake."
                         : "The base's slider lever is the throttle; S or ↓ still brakes.")
                        .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                }

                VStack(alignment: .leading, spacing: 8) {
                    SectionLabel(text: "Through the lever")
                    HStack(spacing: 12) {
                        Slider(value: Binding(get: { drv.shake }, set: { drv.shake = $0 }), in: 0...2)
                            .tint(Theme.live)
                            .accessibilityLabel("Shake strength")
                        Text("\(Int((drv.shake * 100).rounded()))%")
                            .font(Theme.mono(12, .semibold)).foregroundStyle(Theme.ink)
                            .frame(width: 44, alignment: .trailing)
                    }
                    Text(feelNote)
                        .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                        .fixedSize(horizontal: false, vertical: true)
                }

                VStack(alignment: .leading, spacing: 6) {
                    SectionLabel(text: "Best runs")
                    stat("0–100 km/h", model.drive?.best0100)
                    stat("Quarter mile", model.drive?.bestQuarter)
                }

                VStack(alignment: .leading, spacing: 6) {
                    SectionLabel(text: "Keys")
                    keyRow("W  ↑", "Throttle")
                    keyRow("S  ↓", "Brake")
                    keyRow("Space", "Clutch")
                    keyRow("E", "Start the engine")
                    keyRow("R", "Reset the car")
                }
            }
            .padding(20)
        }
        .background(Theme.rail)
    }

    private var feelNote: String {
        let pct = Int((model.feel.strength * 100).rounded())
        if model.shifter != nil {
            return "With the base as a gear shifter, none of this reaches the lever: the base ignores Trim's force in that mode. Use Trim's gate above to feel it."
        }
        return "Engine, road, limiter, a gear going in, a rough shift's lurch and lugging come up through the lever on top of Trim's gate, scaled by this and by Trim effects (\(pct)%, on the Force page)."
    }

    private func stat(_ name: String, _ v: Double?) -> some View {
        HStack {
            Text(name).font(.system(size: 12.5)).foregroundStyle(Theme.ink2)
            Spacer()
            Text(v.map { String(format: "%.2f s", $0) } ?? "–").font(Theme.mono(12.5, .medium)).foregroundStyle(Theme.ink)
        }
    }

    private func keyRow(_ k: String, _ what: String) -> some View {
        HStack(spacing: 10) {
            Text(k).font(Theme.mono(11.5, .semibold)).foregroundStyle(Theme.ink)
                .padding(.horizontal, 6).padding(.vertical, 2)
                .background(Theme.plate, in: RoundedRectangle(cornerRadius: 4))
                .frame(width: 64, alignment: .leading)
            Text(what).font(.system(size: 12)).foregroundStyle(Theme.ink2)
        }
    }
}

/// Fly or Drive, at the top of Practice's side rail.
struct PracticeSwitch: View {
    @Bindable var model: AppModel
    var body: some View {
        Picker("Practice", selection: $model.practiceMode) {
            ForEach(PracticeMode.allCases) { Text($0.rawValue).tag($0) }
        }
        .pickerStyle(.segmented).labelsHidden()
    }
}

/// The road at dusk, in perspective, moving with the car.
private struct RoadPainter {
    var drive: TrimCore.DriveView?
    var t: Double

    func draw(_ c: inout GraphicsContext, _ size: CGSize) {
        let w = size.width, h = size.height
        let shake = (drive?.shake ?? 0) * 2.2
        let jx = shake * sin(t * 71), jy = shake * sin(t * 53 + 1)
        let horizon = h * 0.44 + jy
        let f = h * 0.95
        let camH = 1.15
        c.fill(Path(CGRect(origin: .zero, size: size)), with: .linearGradient(
            Gradient(colors: [Color(hex: 0x0C1216), Color(hex: 0x1F2329), Color(hex: 0x3A2E25)]),
            startPoint: .zero, endPoint: CGPoint(x: 0, y: horizon)))
        c.fill(Path(CGRect(x: 0, y: horizon, width: w, height: h - horizon)), with: .color(Color(hex: 0x0F1213)))

        // hills
        var hills = Path()
        hills.move(to: CGPoint(x: 0, y: horizon))
        for i in stride(from: 0.0, through: Double(w), by: 6) {
            let y = horizon - 18 - 14 * sin(i / 140 + 1.3) - 9 * sin(i / 53)
            hills.addLine(to: CGPoint(x: i, y: y))
        }
        hills.addLine(to: CGPoint(x: w, y: horizon))
        hills.closeSubpath()
        c.fill(hills, with: .color(Color(hex: 0x151A1D)))

        let dist = drive?.distanceM ?? 0
        func p(_ x: Double, _ z: Double) -> CGPoint {
            CGPoint(x: w / 2 + jx + f * x / z, y: horizon + f * camH / z)
        }
        let near = 1.6, far = 600.0
        let left = -5.3, right = 1.9, centre = -1.7
        var road = Path()
        road.move(to: p(left, near)); road.addLine(to: p(right, near))
        road.addLine(to: p(right, far)); road.addLine(to: p(left, far)); road.closeSubpath()
        c.fill(road, with: .color(Color(hex: 0x23282B)))
        for x in [left + 0.25, right - 0.25] {
            var e = Path()
            e.move(to: p(x, near)); e.addLine(to: p(x, far))
            c.stroke(e, with: .color(Color(hex: 0xB9B6AC, alpha: 0.55)), lineWidth: 1.4)
        }
        // centre dashes
        let period = 12.0, dash = 3.2
        let phase = dist.truncatingRemainder(dividingBy: period)
        for k in 0..<45 {
            let z0 = Double(k) * period - phase + 1.0
            guard z0 + dash > near else { continue }
            let a = max(z0, near), b = z0 + dash
            var q = Path()
            q.move(to: p(centre - 0.07, a)); q.addLine(to: p(centre + 0.07, a))
            q.addLine(to: p(centre + 0.07, b)); q.addLine(to: p(centre - 0.07, b)); q.closeSubpath()
            c.fill(q, with: .color(Color(hex: 0xF3EFE4, alpha: 0.75)))
        }
        // posts with amber reflectors
        let gap = 25.0
        let ph = dist.truncatingRemainder(dividingBy: gap)
        for k in 0..<24 {
            let z = Double(k) * gap - ph + 3
            guard z > near else { continue }
            for x in [right + 1.0, left - 1.0] {
                let base = p(x, z), top = CGPoint(x: base.x, y: horizon + f * (camH - 1.0) / z)
                let wPx = max(1, f * 0.1 / z)
                c.fill(Path(CGRect(x: base.x - wPx / 2, y: top.y, width: wPx, height: base.y - top.y)),
                       with: .color(Color(hex: 0x80877F, alpha: 0.6)))
                c.fill(Path(CGRect(x: base.x - wPx / 2, y: top.y, width: wPx, height: max(1, wPx * 1.2))),
                       with: .color(Theme.live.opacity(0.85)))
            }
        }
        // a faint vignette
        c.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(
            Gradient(colors: [.clear, Color.black.opacity(0.35)]), center: CGPoint(x: w / 2, y: h * 0.55),
            startRadius: min(w, h) * 0.35, endRadius: max(w, h) * 0.75))
    }
}

/// The tachometer, shift lights, gear and speed.
private struct Cluster: View {
    var drive: TrimCore.DriveView
    var t: Double

    var body: some View {
        Canvas { c, size in
            let cx = size.width / 2, cy = size.height * 0.58
            let r = min(size.width / 2, size.height * 0.56) - 6
            let maxRpm = max(drive.maxRpm, 1)
            func ang(_ rpm: Double) -> Angle { .degrees(135 + 270 * min(1, max(0, rpm / maxRpm))) }
            // the dial
            c.fill(Path(ellipseIn: CGRect(x: cx - r - 4, y: cy - r - 4, width: (r + 4) * 2, height: (r + 4) * 2)),
                   with: .color(Theme.ground.opacity(0.78)))
            var arc = Path()
            arc.addArc(center: CGPoint(x: cx, y: cy), radius: r - 6, startAngle: ang(0), endAngle: ang(maxRpm), clockwise: false)
            c.stroke(arc, with: .color(Theme.rule), lineWidth: 3)
            var red = Path()
            red.addArc(center: CGPoint(x: cx, y: cy), radius: r - 6, startAngle: ang(drive.redlineRpm), endAngle: ang(maxRpm), clockwise: false)
            c.stroke(red, with: .color(Theme.stop), lineWidth: 5)
            for k in stride(from: 0.0, through: maxRpm, by: 500) {
                let a = ang(k).radians
                let major = k.truncatingRemainder(dividingBy: 1000) == 0
                let r0 = r - (major ? 18 : 12), r1 = r - 8
                var tick = Path()
                tick.move(to: CGPoint(x: cx + cos(a) * r0, y: cy + sin(a) * r0))
                tick.addLine(to: CGPoint(x: cx + cos(a) * r1, y: cy + sin(a) * r1))
                c.stroke(tick, with: .color(k >= drive.redlineRpm ? Theme.stop : Theme.ink3), lineWidth: major ? 2 : 1)
                if major {
                    let rl = r - 30
                    c.draw(Text("\(Int(k / 1000))").font(Theme.mono(11, .medium)).foregroundStyle(Theme.ink3),
                           at: CGPoint(x: cx + cos(a) * rl, y: cy + sin(a) * rl))
                }
            }
            // the needle
            let a = ang(drive.rpm).radians
            var needle = Path()
            needle.move(to: CGPoint(x: cx + cos(a) * r * 0.46, y: cy + sin(a) * r * 0.46))
            needle.addLine(to: CGPoint(x: cx + cos(a) * (r - 10), y: cy + sin(a) * (r - 10)))
            c.stroke(needle, with: .color(Theme.live), style: StrokeStyle(lineWidth: 3, lineCap: .round))
            // gear and speed
            c.draw(Text(gearLabel(Int(drive.gear)))
                    .font(Theme.mono(54, .semibold))
                    .foregroundStyle(drive.grinding ? Theme.conflict : (drive.gear == 0 ? Theme.ink3 : Theme.ink)),
                   at: CGPoint(x: cx, y: cy + 4))
            c.draw(Text("\(Int(drive.speedKmh.rounded()))").font(Theme.mono(20, .semibold)).foregroundStyle(Theme.ink),
                   at: CGPoint(x: cx, y: cy + r * 0.58))
            c.draw(Text("km/h").font(.system(size: 10, weight: .medium)).foregroundStyle(Theme.ink3),
                   at: CGPoint(x: cx, y: cy + r * 0.58 + 16))

            // shift lights, above the dial
            let n = 10
            let lit = drive.limiter ? (sin(t * 2 * .pi * 9) > 0 ? n : 0) : Int((drive.shiftLight * Double(n)).rounded(.up))
            let lw: CGFloat = 16, gap: CGFloat = 6
            let total = CGFloat(n) * lw + CGFloat(n - 1) * gap
            for i in 0..<n {
                let x = cx - total / 2 + CGFloat(i) * (lw + gap)
                let rect = CGRect(x: x, y: 4, width: lw, height: 7)
                let col: Color = drive.limiter ? Theme.stop : (i < 4 ? Theme.ok : i < 7 ? Theme.live : Theme.stop)
                c.fill(Path(roundedRect: rect, cornerRadius: 2), with: .color(i < lit ? col : Theme.ruleSoft))
            }
        }
        .accessibilityHidden(true)
    }
}
