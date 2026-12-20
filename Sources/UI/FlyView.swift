import SwiftUI
import simd

/// Fly: a small built-in sim for feeling what force feedback can do. A synthetic-vision view with an amber HUD,
/// demos down the side, and the feel knobs that turn flight into force.
struct FlyView: View {
    @Bindable var model: AppModel
    private var sim: FlightSim { model.flight }
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                TimelineView(.animation) { _ in
                    let frame = HUDFrame(sim: sim, model: model, reduceMotion: reduceMotion)
                    ZStack {
                        World3D(box: sim.sceneBox)
                        Canvas { c, size in HUDPainter(f: frame, size: size).draw(&c) }
                    }
                    .offset(x: frame.shake.x, y: frame.shake.y)
                    .scaleEffect(1.03)
                }
                .clipped()
                .background(Theme.well)
                .accessibilityLabel("Flight view")
                .accessibilityValue("\(Int(sim.readout.speedKt)) knots, \(Int(sim.readout.altFt)) feet, \(String(format: "%.1f", sim.readout.g)) G")
                captionBar
            }
            Rectangle().fill(Theme.rule).frame(width: 1)
            rail.frame(width: 312)
        }
        .background(Theme.ground)
        .onAppear { sim.attach(model); if !sim.running { sim.select(sim.demo) } }
        .onDisappear { sim.detach() }
    }

    // MARK: - caption

    private var captionBar: some View {
        VStack(spacing: 0) {
            GeometryReader { g in
                let p = sim.demo.length.map { min(1, sim.elapsed / $0) } ?? 0
                Rectangle().fill(Theme.live).frame(width: g.size.width * p, height: 2)
                    .opacity(sim.running && sim.demo.length != nil ? 1 : 0)
            }
            .frame(height: 2)
            HStack(alignment: .center, spacing: 18) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(sim.demo.name)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(sim.running ? Theme.live : Theme.ink3)
                    Text(statusLine)
                        .font(.system(size: 15))
                        .foregroundStyle(Theme.ink)
                        .lineLimit(2)
                        .fixedSize(horizontal: false, vertical: true)
                        .animation(.easeOut(duration: 0.2), value: statusLine)
                }
                Spacer(minLength: 12)
                Button { sim.soundOn.toggle() } label: {
                    Image(systemName: sim.soundOn ? "speaker.wave.2.fill" : "speaker.slash.fill")
                        .frame(width: 18)
                }
                .buttonStyle(.borderless)
                .foregroundStyle(sim.soundOn ? Theme.ink2 : Theme.ink4)
                .help(sim.soundOn ? "Sound on" : "Sound off")
                .accessibilityLabel(sim.soundOn ? "Turn sound off" : "Turn sound on")
                Button { sim.chase.toggle() } label: {
                    Text(sim.chase ? "Cockpit" : "Outside")
                }
                .keyboardShortcut("v", modifiers: [])
                .help("Switch between the cockpit and an outside view (V)")
                if sim.running, let len = sim.demo.length {
                    Text(clock(len - sim.elapsed)).font(Theme.mono(13)).foregroundStyle(Theme.ink3)
                        .monospacedDigit()
                }
                if sim.running {
                    Button("Stop") { sim.stop() }
                        .keyboardShortcut(.cancelAction)
                        .controlSize(.large)
                } else {
                    Button { sim.start() } label: { Text("Start").frame(minWidth: 64) }
                        .keyboardShortcut(.defaultAction)
                        .buttonStyle(.borderedProminent)
                        .tint(Theme.live)
                        .foregroundStyle(Theme.stripInk)
                        .controlSize(.large)
                }
            }
            .padding(.horizontal, 22)
            .padding(.vertical, 14)
        }
        .background(Theme.rail)
    }

    private var statusLine: String {
        if !model.connected { return "The stick isn't connected. You can still look around; plug it in to fly." }
        if model.forceHalted && sim.running { return "Force is stopped, so you'll see the demo but not feel it. Resume force in the toolbar." }
        return sim.caption
    }

    private func clock(_ s: Double) -> String {
        let t = max(0, Int(s.rounded(.up)))
        return String(format: "%d:%02d", t / 60, t % 60)
    }

    // MARK: - rail

    private var rail: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                PracticeSwitch(model: model).padding(.bottom, 20)
                SectionLabel(text: "Demos").padding(.bottom, 8)
                VStack(spacing: 2) {
                    ForEach(Demo.allCases) { d in demoRow(d) }
                }

                if let spring = model.base[.spring], spring > 45 {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("The base's own centre spring is at \(spring)%. That fixed pull drowns out the flight forces; real force sticks let the sim do the centring.")
                            .font(.system(size: 11.5)).foregroundStyle(Theme.ink2)
                            .fixedSize(horizontal: false, vertical: true)
                        Button("Lower it to 25% for flying") { model.setBase(.spring, 25) }
                            .controlSize(.small)
                        Text("Undo any time with Restore previous on the Force page.")
                            .font(.system(size: 11)).foregroundStyle(Theme.ink4)
                    }
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 6).fill(Theme.plate))
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.live.opacity(0.5)))
                    .padding(.top, 20)
                }
                SectionLabel(text: "Feel").padding(.top, 24)
                Text("Changes apply while you fly.")
                    .font(.system(size: 11.5)).foregroundStyle(Theme.ink4)
                    .padding(.top, 3).padding(.bottom, 12)
                VStack(alignment: .leading, spacing: 16) {
                    knob("Strength", "Scales every force Trim makes.", $model.feel.strength, now: nil)
                    knob("Heavier with G", "Pitch loads up as you pull.", $model.simFeel.gWeight,
                         now: "pitch ×" + String(format: "%.1f", sim.readout.pitchWeight))
                    knob("Heavier with speed", "Both axes stiffen as airspeed builds.", $model.simFeel.speedWeight, now: nil)
                    knob("Roll's share", "How much of that weight reaches roll.", $model.simFeel.rollShare,
                         now: "roll ×" + String(format: "%.1f", sim.readout.rollWeight))
                    knob("Turbulence", "Gusts and chop.", $model.simFeel.turbulence,
                         now: sim.readout.turbulence > 0 ? percent(sim.readout.turbulence, signed: false) : nil)
                    knob("Buffet and flutter", "Shudder near the stall and past the speed limit.", $model.simFeel.buffet,
                         now: sim.readout.buffet > 0 ? percent(sim.readout.buffet, signed: false) : nil)
                    knob("Guns", "Rattle while the trigger is held.", $model.simFeel.guns, now: nil)
                }
                Text("⌘. stops all force at once.")
                    .font(.system(size: 11)).foregroundStyle(Theme.ink4)
                    .padding(.top, 20)
            }
            .padding(20)
        }
        .background(Theme.ground)
    }

    private func demoRow(_ d: Demo) -> some View {
        let selected = sim.demo == d
        return Button { sim.select(d) } label: {
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline) {
                    Text(d.name)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(selected && sim.running ? Theme.live : Theme.ink)
                    Spacer()
                    Text(d.length.map { clock($0) } ?? "open")
                        .font(Theme.mono(11)).foregroundStyle(Theme.ink4)
                }
                Text(d.blurb)
                    .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 6).fill(selected ? Theme.plate : .clear))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(selected ? Theme.rule : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    private func knob(_ title: String, _ detail: String, _ v: Binding<Double>, now: String?) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.ink)
                Spacer()
                if let now { Text(now).font(Theme.mono(11)).foregroundStyle(Theme.live) }
                Text(percent(v.wrappedValue, signed: false)).font(Theme.mono(11)).foregroundStyle(Theme.ink3)
                    .frame(width: 36, alignment: .trailing)
            }
            Slider(value: v, in: 0...1).tint(Theme.live).controlSize(.small)
                .accessibilityLabel(title)
            Text(detail).font(.system(size: 11)).foregroundStyle(Theme.ink4)
        }
    }
}

// MARK: - one frame of state, copied out for drawing

struct HUDFrame {
    var pos: V3, fwd: V3, up: V3
    var speed: Double, load: Double, aoa: Double, stall: Double, buffet: Double
    var turb: Double, flash: Double
    var bullets: [(V3, V3, Double)]
    var clouds: [V3]
    var streaks: [V3]
    var forceNote: String
    var eye: V3, eyeFwd: V3, eyeUp: V3
    var chase: Bool
    var targets: [(pos: V3, vel: V3, burning: Bool)]
    var lastHit: Double
    var kills: Int
    var dogfight: Bool
    var missileMode: Bool
    var missilesLeft: Int
    var lockPos: V3?
    var lockProgress: Double
    var throttle: Double
    var afterburner: Bool
    var manualThrottle: Bool
    var stick: SIMD2<Double>, force: SIMD2<Double>, ghost: SIMD2<Double>?
    var gTarget: Double?
    var shake: SIMD2<Double>
    var pitchWeight: Double, rollWeight: Double
    var reduceMotion: Bool
    var t: Double

    @MainActor init(sim: FlightSim, model: AppModel, reduceMotion: Bool) {
        pos = sim.pos; fwd = sim.fwd; up = sim.up
        speed = sim.speed; load = sim.load; aoa = sim.aoa; stall = sim.stall; buffet = sim.buffetLevel
        turb = sim.turb; flash = sim.flash
        bullets = sim.bullets.map { ($0.p, $0.v, $0.age) }
        clouds = sim.clouds
        streaks = sim.streaks
        eye = sim.camPos; eyeFwd = sim.camFwd; eyeUp = sim.camUp
        chase = sim.chase
        targets = sim.bandits.map { ($0.pos, $0.fwd * $0.speed, $0.burning != nil) }
        lastHit = sim.lastHit
        kills = sim.kills
        dogfight = sim.demo == .dogfight && sim.running
        missileMode = sim.weapon == .missile
        missilesLeft = sim.missilesLeft
        lockPos = sim.lockID.flatMap { id in sim.bandits.first { $0.id == id }?.pos }
        lockProgress = sim.lockProgress
        throttle = sim.throttle_
        afterburner = sim.afterburner
        manualThrottle = sim.throttleAxis != nil && (sim.demo == .free || sim.demo == .dogfight)
        if !model.connected { forceNote = "no stick" }
        else if model.forceHalted { forceNote = "force stopped" }
        else if !model.forceOn { forceNote = "force off" }
        else if model.ffbFailures > 0 { forceNote = "base refused \(model.ffbFailures)" }
        else if model.forceError != nil { forceNote = "base refused" }
        else { forceNote = String(format: "force %.0f%%", simd_length(model.forceNow) * model.feel.strength * 100) }
        stick = sim.stick; force = model.forceNow; ghost = sim.ghostTarget
        gTarget = sim.gTarget
        shake = reduceMotion ? .zero : sim.shakeView
        pitchWeight = sim.readout.pitchWeight; rollWeight = sim.readout.rollWeight
        self.reduceMotion = reduceMotion
        t = Date.timeIntervalSinceReferenceDate
    }
}

// MARK: - drawing

struct HUDPainter {
    let f: HUDFrame
    let size: CGSize

    private var right: V3 { simd_normalize(simd_cross(f.eyeUp, f.eyeFwd)) }
    private var focal: Double { Double(size.height) * 0.95 }
    private var center: CGPoint {
        CGPoint(x: size.width / 2, y: size.height / 2)
    }
    private var hud: Color { Theme.live }

    func draw(_ c: inout GraphicsContext) {
        // sky, ground, clouds and aircraft come from the 3D world underneath
        streaks(&c)
        bullets(&c)
        if f.flash > 0 { lightning(&c) }
        vignette(&c)
        if f.chase { chaseReadout(&c) } else { hudLayer(&c) }
        targets(&c)
        aim(&c)
        stickInset(&c)
    }

    // camera space: x right, y up, z forward
    private func cam(_ d: V3) -> V3 { V3(simd_dot(d, right), simd_dot(d, f.eyeUp), simd_dot(d, f.eyeFwd)) }
    private func screen(_ p: V3) -> CGPoint {
        CGPoint(x: center.x + focal * p.x / p.z, y: center.y - focal * p.y / p.z)
    }
    private func projectDir(_ d: V3) -> CGPoint? {
        let p = cam(d); return p.z > 0.05 ? screen(p) : nil
    }

    // MARK: sky and ground

    private func sky(_ c: inout GraphicsContext) {
        let r = right, F = focal
        // ray.y over the screen is A·x + B·y + C; negative is ground
        let A = r.y / F, B = -f.up.y / F
        let C = f.fwd.y - Double(center.x) * A - Double(center.y) * B
        let rect = CGRect(origin: .zero, size: size)
        let n = hypot(A, B)
        let skyTop = Color(hex: 0x111518), haze = Color(hex: 0x2A3136), groundNear = Color(hex: 0x15191B), groundFar = Color(hex: 0x1E2427)
        guard n > 1e-9 else {
            c.fill(Path(rect), with: .color(C > 0 ? skyTop : groundNear)); return
        }
        let k = -(A * Double(center.x) + B * Double(center.y) + C) / (n * n)
        let p0 = CGPoint(x: Double(center.x) + A * k, y: Double(center.y) + B * k)
        let toSky = CGVector(dx: A / n, dy: B / n)
        let reach = Double(max(size.width, size.height))
        c.fill(Path(rect), with: .linearGradient(Gradient(colors: [haze, skyTop]), startPoint: p0,
                                                 endPoint: CGPoint(x: p0.x + toSky.dx * reach * 0.7, y: p0.y + toSky.dy * reach * 0.7)))
        // clip the screen rectangle to the ground side
        let corners = [CGPoint(x: 0, y: 0), CGPoint(x: size.width, y: 0), CGPoint(x: size.width, y: size.height), CGPoint(x: 0, y: size.height)]
        func v(_ p: CGPoint) -> Double { A * Double(p.x) + B * Double(p.y) + C }
        var poly: [CGPoint] = []
        for i in 0..<4 {
            let a = corners[i], b = corners[(i + 1) % 4]
            let va = v(a), vb = v(b)
            if va < 0 { poly.append(a) }
            if (va < 0) != (vb < 0) {
                let t = va / (va - vb)
                poly.append(CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t))
            }
        }
        if poly.count >= 3 {
            var g = Path(); g.addLines(poly); g.closeSubpath()
            c.fill(g, with: .linearGradient(Gradient(colors: [groundFar, groundNear]), startPoint: p0,
                                             endPoint: CGPoint(x: p0.x - toSky.dx * reach * 0.6, y: p0.y - toSky.dy * reach * 0.6)))
            // a fine horizon line
            let along = CGVector(dx: -toSky.dy, dy: toSky.dx)
            var h = Path()
            h.move(to: CGPoint(x: p0.x - along.dx * reach * 2, y: p0.y - along.dy * reach * 2))
            h.addLine(to: CGPoint(x: p0.x + along.dx * reach * 2, y: p0.y + along.dy * reach * 2))
            c.stroke(h, with: .color(Color(hex: 0x3A4247)), lineWidth: 1)
        }
    }

    /// A ring of far ridges, so turning and banking read against something.
    private func mountains(_ c: inout GraphicsContext) {
        let fill = Color(hex: 0x1A2023)
        var run: [(CGPoint, CGPoint)] = []
        func flush() {
            guard run.count >= 2 else { run = []; return }
            var p = Path()
            p.addLines(run.map(\.0) + run.reversed().map(\.1))
            p.closeSubpath()
            c.fill(p, with: .color(fill))
            run = []
        }
        for i in 0...120 {
            let az = Double(i) * 3 * .pi / 180
            let e = (0.5 + 1.4 * (0.5 + 0.5 * sin(az * 3 + 1.3)) * (0.6 + 0.4 * sin(az * 7.7)) + 0.35 * sin(az * 17)) * .pi / 180
            let dirTop = V3(sin(az) * cos(e), sin(e), cos(az) * cos(e))
            let dirBase = V3(sin(az), -0.004, cos(az))
            if let a = projectDir(dirTop), let b = projectDir(dirBase), cam(dirTop).z > 0.2 {
                run.append((a, b))
            } else { flush() }
        }
        flush()
    }

    private func grid(_ c: inout GraphicsContext) {
        let spacing = 600.0, range = 9000.0, seg = 1200.0
        let ox = (f.pos.x / spacing).rounded() * spacing, oz = (f.pos.z / spacing).rounded() * spacing
        var buckets = [Path](repeating: Path(), count: 4)
        func line(_ a: V3, _ b: V3) {
            var pa = cam(a - f.eye), pb = cam(b - f.eye)
            let near = 8.0
            if pa.z < near && pb.z < near { return }
            if pa.z < near { pa = pa + (pb - pa) * ((near - pa.z) / (pb.z - pa.z)) }
            if pb.z < near { pb = pb + (pa - pb) * ((near - pb.z) / (pa.z - pb.z)) }
            let dist = simd_length((a + b) / 2 - f.eye)
            let k = min(3, Int(dist / range * 4))
            var p = buckets[k]
            p.move(to: screen(pa)); p.addLine(to: screen(pb))
            buckets[k] = p
        }
        var i = -range
        while i <= range {
            var s = -range
            while s < range {
                line(V3(ox + i, 0, oz + s), V3(ox + i, 0, oz + s + seg))
                line(V3(ox + s, 0, oz + i), V3(ox + s + seg, 0, oz + i))
                s += seg
            }
            i += spacing
        }
        for (k, p) in buckets.enumerated() {
            c.stroke(p, with: .color(Color(hex: 0x3B4A47).opacity([0.75, 0.5, 0.3, 0.14][k])), lineWidth: 1)
        }
    }

    private func clouds(_ c: inout GraphicsContext) {
        guard !f.clouds.isEmpty else { return }
        let pts = f.clouds.map { cam($0 - f.eye) }.filter { $0.z > 30 }.sorted { $0.z > $1.z }
        c.drawLayer { l in
            l.addFilter(.blur(radius: 14))
            for p in pts {
                let s = screen(p), r = focal * 380 / p.z
                let fade = min(1, (5000 - p.z) / 1500) * min(1, p.z / 250)
                l.fill(Path(ellipseIn: CGRect(x: s.x - r * 1.6, y: s.y - r * 0.7, width: r * 3.2, height: r * 1.4)),
                       with: .color(Color(hex: 0x313A3F).opacity(0.75 * fade)))
            }
        }
    }

    /// Fair-weather cumulus scattered over the whole map, so there's always something to fly past.
    private func puffs(_ c: inout GraphicsContext) {
        let cell = 1800.0
        let cx = Int((f.pos.x / cell).rounded()), cz = Int((f.pos.z / cell).rounded())
        var pts: [(V3, Double)] = []
        for i in (cx - 5)...(cx + 5) {
            for j in (cz - 5)...(cz + 5) {
                var r = SeededRandom(seed: UInt64(bitPattern: Int64(i &* 73_856_093 ^ j &* 19_349_663)))
                guard r.next() < 0.45 else { continue }
                let w = V3((Double(i) + r.next() - 0.5) * cell, 750 + r.next() * 500, (Double(j) + r.next() - 0.5) * cell)
                let p = cam(w - f.eye)
                if p.z > 40 { pts.append((p, 160 + r.next() * 220)) }
            }
        }
        pts.sort { $0.0.z > $1.0.z }
        c.drawLayer { l in
            l.addFilter(.blur(radius: 10))
            for (p, size) in pts {
                let s = screen(p), rad = focal * size / p.z
                let fade = min(1, (10_000 - p.z) / 3000) * min(1, p.z / 150)
                l.fill(Path(ellipseIn: CGRect(x: s.x - rad * 1.7, y: s.y - rad * 0.55, width: rad * 3.4, height: rad * 1.1)),
                       with: .color(Color(hex: 0x4A5459).opacity(0.55 * fade)))
                l.fill(Path(ellipseIn: CGRect(x: s.x - rad * 0.9, y: s.y - rad * 0.95, width: rad * 1.8, height: rad * 1.2)),
                       with: .color(Color(hex: 0x56616A).opacity(0.5 * fade)))
            }
        }
    }

    private func streaks(_ c: inout GraphicsContext) {
        let len = min(60, f.speed * 0.045)
        for w in f.streaks {
            let a = cam(w - f.eye), b = cam(w + f.fwd * len - f.eye)
            guard a.z > 3, b.z > 3 else { continue }
            var p = Path(); p.move(to: screen(a)); p.addLine(to: screen(b))
            let near = max(0, 1 - a.z / 400)
            c.stroke(p, with: .color(Theme.ink.opacity(0.32 * near)), lineWidth: 1 + 1.2 * near)
        }
    }

    private func bullets(_ c: inout GraphicsContext) {
        for (p, v, age) in f.bullets {
            let a = cam(p - f.eye), b = cam(p - v * 0.03 - f.eye)
            guard a.z > 5, b.z > 5 else { continue }
            var path = Path(); path.move(to: screen(a)); path.addLine(to: screen(b))
            c.stroke(path, with: .color(hud.opacity(max(0, 1 - age / 1.6))), lineWidth: 1.6)
        }
    }

    private func lightning(_ c: inout GraphicsContext) {
        if !f.reduceMotion {
            c.fill(Path(CGRect(origin: .zero, size: size)), with: .color(Theme.ink.opacity(f.flash * 0.22)))
        }
        // a bolt off to one side, the same shape for the whole flash
        var rng = SeededRandom(seed: UInt64(f.t / 4))
        var p = Path()
        var x = Double(size.width) * (0.25 + 0.5 * rng.next()), y = 0.0
        p.move(to: CGPoint(x: x, y: y))
        while y < Double(size.height) * 0.5 {
            x += (rng.next() - 0.5) * 50; y += 18 + rng.next() * 26
            p.addLine(to: CGPoint(x: x, y: y))
        }
        c.stroke(p, with: .color(Theme.ink.opacity(f.flash)), lineWidth: 1.6)
    }

    private func vignette(_ c: inout GraphicsContext) {
        func smooth(_ a: Double, _ b: Double, _ x: Double) -> Double { let t = max(0, min(1, (x - a) / (b - a))); return t * t * (3 - 2 * t) }
        let black = smooth(5.6, 9.3, f.load), red = smooth(1.0, 2.6, -f.load)
        guard black > 0.01 || red > 0.01 else { return }
        let d = Double(max(size.width, size.height))
        let ctr = CGPoint(x: size.width / 2, y: size.height * 0.47)
        if black > 0.01 {
            c.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(
                Gradient(stops: [.init(color: .black.opacity(0), location: 0),
                                 .init(color: .black.opacity(0.96 * black), location: 1)]),
                center: ctr, startRadius: d * (0.42 - 0.3 * black), endRadius: d * (0.62 - 0.12 * black)))
        }
        if red > 0.01 {
            c.fill(Path(CGRect(origin: .zero, size: size)), with: .radialGradient(
                Gradient(stops: [.init(color: Theme.stop.opacity(0), location: 0),
                                 .init(color: Theme.stop.opacity(0.7 * red), location: 1)]),
                center: ctr, startRadius: d * 0.2, endRadius: d * 0.6))
        }
    }

    // MARK: HUD

    private func hudLayer(_ c: inout GraphicsContext) {
        let w = Double(size.width), h = Double(size.height)
        let field = CGRect(x: center.x - w * 0.26, y: center.y - h * 0.34, width: w * 0.52, height: h * 0.62)
        let heading = atan2(f.fwd.x, f.fwd.z)

        // pitch ladder, clipped to the glass
        c.drawLayer { l in
            l.clip(to: Path(roundedRect: field, cornerRadius: 8))
            for deg in stride(from: -80, through: 80, by: 5) {
                let th = Double(deg) * .pi / 180
                let d = V3(sin(heading) * cos(th), sin(th), cos(heading) * cos(th))
                let d2 = V3(sin(heading + 0.02) * cos(th), sin(th), cos(heading + 0.02) * cos(th))
                guard let p = projectDir(d), let p2 = projectDir(d2) else { continue }
                let len = hypot(p2.x - p.x, p2.y - p.y)
                guard len > 0.001 else { continue }
                let u = CGVector(dx: (p2.x - p.x) / len, dy: (p2.y - p.y) / len)
                let major = deg % 10 == 0
                let half: CGFloat = deg == 0 ? CGFloat(w * 0.22) : (major ? 66 : 38)
                let gap: CGFloat = deg == 0 ? 44 : 26
                var path = Path()
                for s in [-1.0, 1.0] {
                    path.move(to: CGPoint(x: p.x + u.dx * gap * s, y: p.y + u.dy * gap * s))
                    path.addLine(to: CGPoint(x: p.x + u.dx * half * s, y: p.y + u.dy * half * s))
                }
                let style = deg < 0 ? StrokeStyle(lineWidth: 1.4, dash: [7, 5]) : StrokeStyle(lineWidth: deg == 0 ? 1.6 : 1.4)
                l.stroke(path, with: .color(hud.opacity(deg == 0 ? 0.95 : 0.8)), style: style)
                if major && deg != 0 {
                    for s in [-1.0, 1.0] {
                        let at = CGPoint(x: p.x + u.dx * (half + 16) * s, y: p.y + u.dy * (half + 16) * s)
                        l.draw(Text("\(abs(deg))").font(Theme.mono(10.5)).foregroundStyle(hud.opacity(0.85)), at: at)
                    }
                }
            }
            // flight path marker: where the aircraft is actually going
            let a = f.aoa * .pi / 180
            if let v = projectDir(f.fwd * cos(a) - f.up * sin(a)) {
                var m = Path()
                m.addEllipse(in: CGRect(x: v.x - 7, y: v.y - 7, width: 14, height: 14))
                m.move(to: CGPoint(x: v.x - 7, y: v.y)); m.addLine(to: CGPoint(x: v.x - 20, y: v.y))
                m.move(to: CGPoint(x: v.x + 7, y: v.y)); m.addLine(to: CGPoint(x: v.x + 20, y: v.y))
                m.move(to: CGPoint(x: v.x, y: v.y - 7)); m.addLine(to: CGPoint(x: v.x, y: v.y - 14))
                l.stroke(m, with: .color(hud), lineWidth: 1.8)
            }
        }

        // boresight
        var w8 = Path()
        let b = center
        w8.addLines([CGPoint(x: b.x - 18, y: b.y), CGPoint(x: b.x - 9, y: b.y), CGPoint(x: b.x - 4.5, y: b.y + 7),
                     CGPoint(x: b.x, y: b.y), CGPoint(x: b.x + 4.5, y: b.y + 7), CGPoint(x: b.x + 9, y: b.y), CGPoint(x: b.x + 18, y: b.y)])
        c.stroke(w8, with: .color(hud.opacity(0.9)), lineWidth: 1.6)

        // heading tape
        let tapeY = field.minY - 4
        let hdg = (heading * 180 / .pi + 360).truncatingRemainder(dividingBy: 360)
        let pxPerDeg = 6.0
        var ticks = Path()
        for k in stride(from: Int(hdg) - 30, through: Int(hdg) + 30, by: 1) where k % 5 == 0 {
            let x = Double(center.x) + (Double(k) - hdg) * pxPerDeg
            guard abs(x - Double(center.x)) < 170 else { continue }
            ticks.move(to: CGPoint(x: x, y: tapeY)); ticks.addLine(to: CGPoint(x: x, y: tapeY - (k % 10 == 0 ? 9 : 5)))
            if k % 10 == 0 {
                let label = String(format: "%02d", ((k % 360) + 360) % 360 / 10)
                c.draw(Text(label).font(Theme.mono(10.5)).foregroundStyle(hud.opacity(0.85)), at: CGPoint(x: x, y: tapeY - 18))
            }
        }
        c.stroke(ticks, with: .color(hud.opacity(0.8)), lineWidth: 1.3)
        var caret = Path()
        caret.addLines([CGPoint(x: center.x - 5, y: tapeY + 8), CGPoint(x: center.x, y: tapeY + 2), CGPoint(x: center.x + 5, y: tapeY + 8)])
        c.stroke(caret, with: .color(hud), lineWidth: 1.5)

        // speed and altitude
        let midY = Double(center.y)
        box(&c, String(format: "%.0f", f.speed * 1.944), unit: "KT", at: CGPoint(x: field.minX - 18, y: midY), alignRight: true)
        let alt = (f.pos.y * 3.281 / 10).rounded() * 10
        box(&c, alt.formatted(.number.grouping(.automatic).precision(.fractionLength(0))), unit: "FT",
            at: CGPoint(x: field.maxX + 18, y: midY), alignRight: false)

        // throttle under the altitude
        if f.manualThrottle || f.afterburner {
            c.draw(Text(String(format: "THR %.0f%%", f.throttle * 100) + (f.afterburner ? "  AB" : ""))
                    .font(Theme.mono(12.5, .semibold)).foregroundStyle(f.afterburner ? Theme.conflict : hud),
                   at: CGPoint(x: field.maxX + 18, y: midY + 44), anchor: .leading)
        }

        // G and angle of attack, under the speed
        let gx = field.minX - 18
        c.draw(Text(String(format: "G %.1f", f.load)).font(Theme.mono(13, .semibold)).foregroundStyle(f.load > 7.5 ? Theme.conflict : hud),
               at: CGPoint(x: gx, y: midY + 44), anchor: .trailing)
        c.draw(Text(String(format: "α %.0f", f.aoa)).font(Theme.mono(12)).foregroundStyle(f.aoa > 13 ? Theme.conflict : hud.opacity(0.8)),
               at: CGPoint(x: gx, y: midY + 64), anchor: .trailing)
        gGauge(&c, x: field.minX - 6, midY: midY)
    }

    /// Target boxes on every drone ahead, the lead diamond on the nearest, a hit flash.
    private func targets(_ c: inout GraphicsContext) {
        var best: (d: Double, p: V3, v: V3)?
        for t in f.targets {
            let rel = cam(t.pos - f.eye)
            let d = simd_length(t.pos - f.eye)
            guard rel.z > 30, d < 8000 else { continue }
            let s = screen(rel)
            let half: CGFloat = 16
            let col = t.burning ? Theme.ink3 : hud
            c.stroke(Path(CGRect(x: s.x - half, y: s.y - half, width: half * 2, height: half * 2)), with: .color(col), lineWidth: 1.4)
            c.draw(Text(String(format: "%.1f", d / 1000)).font(Theme.mono(10.5)).foregroundStyle(col),
                   at: CGPoint(x: s.x, y: s.y + half + 9))
            if !t.burning, d < (best?.d ?? .infinity) { best = (d, t.pos, t.vel) }
        }
        if let b = best, b.d < 2500 {
            let lead = b.p + b.v * (b.d / (f.speed + 900))
            let rel = cam(lead - f.eye)
            if rel.z > 30 {
                let s = screen(rel)
                var dmd = Path()
                dmd.addLines([CGPoint(x: s.x, y: s.y - 8), CGPoint(x: s.x + 8, y: s.y), CGPoint(x: s.x, y: s.y + 8), CGPoint(x: s.x - 8, y: s.y)])
                dmd.closeSubpath()
                c.stroke(dmd, with: .color(hud), lineWidth: 1.8)
            }
            if f.t - f.lastHit < 0.12 {
                let s = screen(cam(b.p - f.eye))
                var x = Path()
                x.move(to: CGPoint(x: s.x - 22, y: s.y - 22)); x.addLine(to: CGPoint(x: s.x + 22, y: s.y + 22))
                x.move(to: CGPoint(x: s.x + 22, y: s.y - 22)); x.addLine(to: CGPoint(x: s.x - 22, y: s.y + 22))
                c.stroke(x, with: .color(Theme.conflict), lineWidth: 2.4)
            }
        }
        if f.dogfight {
            c.draw(Text("KILLS \(f.kills)").font(Theme.mono(13, .semibold)).foregroundStyle(hud),
                   at: CGPoint(x: center.x, y: Double(size.height) * 0.86))
        }
    }

    /// The gun cross (outside view), the missile seeker circle, the lock, and the weapon line.
    private func aim(_ c: inout GraphicsContext) {
        let boreRel = cam(f.pos + f.fwd * 800 - f.eye)
        guard boreRel.z > 1 else { return }
        let b = screen(boreRel)
        if f.chase {
            var x = Path()
            x.addEllipse(in: CGRect(x: b.x - 10, y: b.y - 10, width: 20, height: 20))
            for (dx, dy) in [(-1.0, 0.0), (1, 0), (0, -1), (0, 1)] {
                x.move(to: CGPoint(x: b.x + dx * 14, y: b.y + dy * 14)); x.addLine(to: CGPoint(x: b.x + dx * 24, y: b.y + dy * 24))
            }
            c.stroke(x, with: .color(hud), lineWidth: 1.6)
            c.fill(Path(ellipseIn: CGRect(x: b.x - 1.8, y: b.y - 1.8, width: 3.6, height: 3.6)), with: .color(hud))
        }
        if f.missileMode {
            let r = focal * tan(10 * Double.pi / 180)
            c.stroke(Path(ellipseIn: CGRect(x: b.x - r, y: b.y - r, width: r * 2, height: r * 2)), with: .color(hud.opacity(0.7)),
                     style: StrokeStyle(lineWidth: 1.3, dash: f.lockProgress >= 1 ? [] : [6, 6]))
            if let lp = f.lockPos {
                let rel = cam(lp - f.eye)
                if rel.z > 10 {
                    let s = screen(rel)
                    if f.lockProgress >= 1 {
                        let blink = Int(f.t * 6) % 2 == 0
                        c.stroke(Path(ellipseIn: CGRect(x: s.x - 22, y: s.y - 22, width: 44, height: 44)), with: .color(Theme.conflict), lineWidth: 2.4)
                        if blink {
                            c.draw(Text("LOCK").font(Theme.mono(13, .bold)).foregroundStyle(Theme.conflict), at: CGPoint(x: s.x, y: s.y - 34))
                        }
                    } else {
                        // brackets close in as the seeker settles
                        let k = 48 - 26 * f.lockProgress
                        var br = Path()
                        for (sx, sy) in [(-1.0, -1.0), (1, -1), (1, 1), (-1, 1)] {
                            let cx = s.x + sx * k, cy = s.y + sy * k
                            br.move(to: CGPoint(x: cx, y: cy - sy * 10)); br.addLine(to: CGPoint(x: cx, y: cy)); br.addLine(to: CGPoint(x: cx - sx * 10, y: cy))
                        }
                        c.stroke(br, with: .color(hud), lineWidth: 1.8)
                    }
                }
            }
        }
        // weapon line, under the boresight
        var w = f.missileMode ? "MSL \(f.missilesLeft)" : "GUN"
        if f.missileMode && f.lockProgress >= 1 { w += "  LOCK" }
        let wy = f.chase ? Double(size.height) - 52 : Double(center.y) + Double(size.height) * 0.26
        c.draw(Text(w).font(Theme.mono(13, .semibold)).foregroundStyle(f.missileMode && f.lockProgress >= 1 ? Theme.conflict : hud),
               at: CGPoint(x: f.chase ? 22 : Double(center.x), y: wy), anchor: f.chase ? .leading : .center)
    }

    /// Outside view: just the numbers, bottom left.
    private func chaseReadout(_ c: inout GraphicsContext) {
        let alt = (f.pos.y * 3.281 / 10).rounded() * 10
        var line = String(format: "%.0f KT   ", f.speed * 1.944) + alt.formatted(.number.precision(.fractionLength(0))) + String(format: " FT   G %.1f", f.load)
        if f.manualThrottle || f.afterburner { line += String(format: "   THR %.0f%%", f.throttle * 100) }
        if f.afterburner { line += " AB" }
        if f.dogfight { line += "   KILLS \(f.kills)" }
        c.draw(Text(line).font(Theme.mono(13, .semibold)).foregroundStyle(hud),
               at: CGPoint(x: 22, y: Double(size.height) - 28), anchor: .leading)
    }

    private func box(_ c: inout GraphicsContext, _ value: String, unit: String, at p: CGPoint, alignRight: Bool) {
        let r = CGRect(x: alignRight ? p.x - 76 : p.x, y: p.y - 14, width: 76, height: 28)
        c.stroke(Path(roundedRect: r, cornerRadius: 3), with: .color(hud.opacity(0.85)), lineWidth: 1.3)
        c.draw(Text(value).font(Theme.mono(14, .semibold)).foregroundStyle(hud), at: CGPoint(x: r.midX, y: r.midY))
        c.draw(Text(unit).font(Theme.mono(10)).foregroundStyle(hud.opacity(0.7)),
               at: CGPoint(x: r.midX, y: r.maxY + 10))
    }

    /// A thin G scale along the left edge of the glass, with the target bracket in the G demo.
    private func gGauge(_ c: inout GraphicsContext, x: Double, midY: Double) {
        let top = midY - 120, bottom = midY + 120
        func y(_ g: Double) -> Double { bottom - (max(-2, min(10, g)) + 2) / 12 * (bottom - top) }
        var scale = Path()
        scale.move(to: CGPoint(x: x, y: top)); scale.addLine(to: CGPoint(x: x, y: bottom))
        for g in stride(from: -2, through: 10, by: 1) {
            let yy = y(Double(g))
            scale.move(to: CGPoint(x: x, y: yy)); scale.addLine(to: CGPoint(x: x - (g % 5 == 0 ? 7 : 4), y: yy))
        }
        c.stroke(scale, with: .color(hud.opacity(0.45)), lineWidth: 1)
        var now = Path()
        now.addLines([CGPoint(x: x + 1, y: y(f.load)), CGPoint(x: x + 8, y: y(f.load) - 4), CGPoint(x: x + 8, y: y(f.load) + 4)])
        now.closeSubpath()
        c.fill(now, with: .color(hud))
        if let t = f.gTarget {
            var br = Path()
            for edge in [t - 0.35, t + 0.35] {
                br.move(to: CGPoint(x: x - 10, y: y(edge))); br.addLine(to: CGPoint(x: x + 12, y: y(edge)))
            }
            let held = abs(f.load - t) < 0.35
            c.stroke(br, with: .color(held ? Theme.ok : hud), lineWidth: 2)
            c.draw(Text(String(format: "%.0f G", t)).font(Theme.mono(11, .semibold)).foregroundStyle(held ? Theme.ok : hud),
                   at: CGPoint(x: x + 16, y: y(t)), anchor: .leading)
        }
    }

    /// What the stick is doing: where it is, where Trim wants it, and the force Trim is sending.
    private func stickInset(_ c: inout GraphicsContext) {
        let s: Double = 118
        let r = CGRect(x: Double(size.width) - s - 18, y: Double(size.height) - s - 40, width: s, height: s)
        c.fill(Path(roundedRect: r, cornerRadius: 6), with: .color(Theme.well.opacity(0.85)))
        c.stroke(Path(roundedRect: r, cornerRadius: 6), with: .color(Theme.rule), lineWidth: 1)
        let mid = CGPoint(x: r.midX, y: r.midY), half = s / 2 - 12
        var cross = Path()
        cross.move(to: CGPoint(x: mid.x - half, y: mid.y)); cross.addLine(to: CGPoint(x: mid.x + half, y: mid.y))
        cross.move(to: CGPoint(x: mid.x, y: mid.y - half)); cross.addLine(to: CGPoint(x: mid.x, y: mid.y + half))
        c.stroke(cross, with: .color(Theme.rule), lineWidth: 1)
        func pt(_ v: SIMD2<Double>) -> CGPoint { CGPoint(x: mid.x + max(-1, min(1, v.x)) * half, y: mid.y + max(-1, min(1, v.y)) * half) }
        if let g = f.ghost {
            let p = pt(g)
            c.stroke(Path(ellipseIn: CGRect(x: p.x - 7, y: p.y - 7, width: 14, height: 14)), with: .color(hud.opacity(0.8)), lineWidth: 1.4)
        }
        let sp = pt(f.stick)
        if simd_length(f.force) > 0.01 {
            var arrow = Path()
            arrow.move(to: sp)
            arrow.addLine(to: CGPoint(x: sp.x + f.force.x * half * 0.9, y: sp.y + f.force.y * half * 0.9))
            c.stroke(arrow, with: .color(hud), style: StrokeStyle(lineWidth: 2.2, lineCap: .round))
        }
        c.fill(Path(ellipseIn: CGRect(x: sp.x - 4.5, y: sp.y - 4.5, width: 9, height: 9)), with: .color(Theme.ink))
        c.draw(Text("Stick").font(.system(size: 10.5, weight: .semibold)).foregroundStyle(Theme.ink3),
               at: CGPoint(x: r.minX + 8, y: r.minY + 10), anchor: .leading)
        c.draw(Text(f.forceNote).font(Theme.mono(10.5)).foregroundStyle(f.forceNote.hasPrefix("force ") ? Theme.live : Theme.conflict),
               at: CGPoint(x: r.maxX - 8, y: r.minY + 10), anchor: .trailing)
        c.draw(Text(String(format: "pitch ×%.1f   roll ×%.1f", f.pitchWeight, f.rollWeight)).font(Theme.mono(10.5)).foregroundStyle(Theme.ink3),
               at: CGPoint(x: r.maxX, y: r.maxY + 14), anchor: .trailing)
    }
}

/// Small deterministic random numbers, for shapes that must hold still between frames.
struct SeededRandom {
    var state: UInt64
    init(seed: UInt64) { state = seed &* 0x9E3779B97F4A7C15 | 1 }
    mutating func next() -> Double {
        state ^= state << 13; state ^= state >> 7; state ^= state << 17
        return Double(state % 10_000) / 10_000
    }
}

