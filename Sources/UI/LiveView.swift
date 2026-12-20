import SwiftUI

/// Live: the stick huge on the left with its numbers under it; the rack of button strips on the right.
struct LiveView: View {
    var model: AppModel

    /// Clicking the plot moves the stick there: it sets the trim point, which Trim's motors glide to and hold.
    private var canMove: Bool { model.forceOn && !model.forceHalted && !model.flight.liveNow }
    private var moved: Bool { model.feel.centerX != 0 || model.feel.centerY != 0 }

    private var moveHint: some View {
        HStack(spacing: 10) {
            Text(canMove
                 ? "Click or drag on the plot and the motors move the stick there and hold it. The hollow ring is where it's held."
                 : model.flight.liveNow ? "MSFS is flying the stick, so clicking the plot is off."
                 : model.forceHalted ? "Force is stopped. Resume force to move the stick from here."
                 : "Trim effects are off, so clicking the plot can't move the stick yet.")
                .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
            Spacer()
            if !model.forceOn && !model.forceHalted && !model.flight.liveNow {
                Button("Turn on Trim effects") { model.setForce(true) }
                    .buttonStyle(.link).font(.system(size: 12))
            }
            if canMove && moved {
                Button("Centre") { model.setTrim(x: 0, y: 0) }
                    .buttonStyle(.link).font(.system(size: 12))
            }
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            VStack(alignment: .leading, spacing: 14) {
                HStack(alignment: .firstTextBaseline) {
                    SectionLabel(text: "Stick")
                    Spacer()
                    if model.connected {
                        Text(degrees)
                            .font(Theme.mono(11.5))
                            .foregroundStyle(Theme.ink3)
                    }
                }
                ZStack {
                    StickPlot(model: model, springCenter: canMove ? CGPoint(x: model.feel.centerX, y: model.feel.centerY) : nil,
                              onPick: canMove ? { x, y in model.setTrim(x: x, y: y) } : nil)
                    if !model.connected { NotConnected() }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                if model.connected { moveHint }
                AxisReadouts(model: model)
            }
            .padding(EdgeInsets(top: 22, leading: 26, bottom: 22, trailing: 26))
            .frame(minWidth: 460, maxWidth: .infinity)

            Rectangle().fill(Theme.ruleSoft).frame(width: 1)

            ButtonRack(model: model)
                .frame(width: 380)
        }
        .background(Theme.ground)
    }

    /// The AB6 travels ±20° in roll and ±17° in pitch.
    private var degrees: String {
        let r = model.rawXY
        let roll = r.x * 20, pitch = -r.y * 17
        func f(_ v: Double, _ pos: String, _ neg: String) -> String {
            abs(v) < 0.05 ? "0.0°" : String(format: "%.1f° %@", abs(v), v > 0 ? pos : neg)
        }
        return "Roll \(f(roll, "right", "left"))   Pitch \(f(pitch, "forward", "back"))"
    }
}

private struct NotConnected: View {
    var body: some View {
        VStack(spacing: 6) {
            Text("Stick not connected")
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Theme.ink)
            Text("Plug the AB6 into the Mac with USB and switch it on.\nTrim finds it on its own.")
                .font(.system(size: 12.5))
                .multilineTextAlignment(.center)
                .foregroundStyle(Theme.ink3)
        }
        .padding(.horizontal, 22).padding(.vertical, 16)
        .background(Theme.rail, in: RoundedRectangle(cornerRadius: 8))
        .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.rule))
    }
}

/// Every axis the base reports. The main two lead; the others are meters with the range seen this
/// session marked, so an axis you haven't touched yet reads as untouched.
struct AxisReadouts: View {
    var model: AppModel

    var body: some View {
        let s = model.state
        VStack(spacing: 1) {
            HStack(spacing: 1) {
                Readout(label: model.name(ofAxis: 0), value: percent(s.normalized(0)), fill: s.normalized(0), centred: true)
                Readout(label: model.name(ofAxis: 1), value: percent(-s.normalized(1)), fill: -s.normalized(1), centred: true)
                Readout(label: model.name(ofAxis: 5), value: percent(s.normalized(5)), fill: s.normalized(5), centred: true, dim: !model.axisIsLive(5))
                HeldTile(model: model)
            }
            HStack(spacing: 1) {
                ThumbTile(model: model)
                ForEach([2, 6, 7], id: \.self) { i in
                    let v = Double(s.axes[i]) / 65535
                    Readout(label: model.name(ofAxis: i), value: String(format: "%5.1f%%", v * 100), fill: v, centred: false,
                            dim: !model.axisIsLive(i), range: model.axisRange[i], small: true)
                }
            }
        }
        .background(Theme.ruleSoft)
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.ruleSoft))
        .opacity(model.connected ? 1 : 0.45)
    }
}

/// What's held right now, by code: the stick's own hat shows here too if the base reports one (the MHG's
/// hats and switches usually arrive as plain buttons).
private struct HeldTile: View {
    var model: AppModel

    var body: some View {
        let held = model.state.pressed + (model.state.hat.map { [Control.hatBase + $0] } ?? [])
        VStack(alignment: .leading, spacing: 5) {
            Text("Held").font(.system(size: 11)).foregroundStyle(Theme.ink3)
            Text(held.isEmpty ? "Nothing" : held.map(Control.code).joined(separator: " "))
                .font(Theme.mono(15, .semibold))
                .foregroundStyle(held.isEmpty ? Theme.ink4 : Theme.live)
                .lineLimit(1)
                .minimumScaleFactor(0.6)
            Rectangle().fill(held.isEmpty ? Theme.rule : Theme.live).frame(height: 3)
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.plate)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Held buttons")
        .accessibilityValue(held.isEmpty ? "None" : held.map(Control.name).joined(separator: ", "))
    }
}

/// The grip's thumbstick (Rx / Ry) as its own small plot, since it moves in two dimensions.
private struct ThumbTile: View {
    var model: AppModel

    var body: some View {
        let s = model.state
        let x = s.normalized(3), y = s.normalized(4)
        let live = model.axisIsLive(3) || model.axisIsLive(4)
        HStack(spacing: 12) {
            Canvas { ctx, size in
                let r = CGRect(origin: .zero, size: size).insetBy(dx: 0.5, dy: 0.5)
                ctx.stroke(Path(ellipseIn: r), with: .color(Theme.rule), lineWidth: 1)
                var cross = Path()
                cross.move(to: CGPoint(x: r.midX, y: r.minY)); cross.addLine(to: CGPoint(x: r.midX, y: r.maxY))
                cross.move(to: CGPoint(x: r.minX, y: r.midY)); cross.addLine(to: CGPoint(x: r.maxX, y: r.midY))
                ctx.stroke(cross, with: .color(Theme.ruleSoft), lineWidth: 1)
                let p = CGPoint(x: r.midX + x * (r.width / 2 - 4), y: r.midY + y * (r.height / 2 - 4))
                ctx.fill(Path(ellipseIn: CGRect(x: p.x - 4, y: p.y - 4, width: 8, height: 8)), with: .color(live ? Theme.live : Theme.ink4))
            }
            .frame(width: 40, height: 40)
            VStack(alignment: .leading, spacing: 3) {
                Text("Thumbstick").font(.system(size: 11)).foregroundStyle(Theme.ink3)
                Text("\(percent(x)) \(percent(-y))")
                    .font(Theme.mono(12, .semibold))
                    .foregroundStyle(live ? Theme.ink : Theme.ink4)
                    .lineLimit(1)
                    .minimumScaleFactor(0.8)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.plate)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Thumbstick")
        .accessibilityValue("X \(percent(x)), Y \(percent(-y))")
    }
}

private struct Readout: View {
    let label: String
    let value: String
    let fill: Double
    let centred: Bool
    var dim = false
    var range: ClosedRange<UInt16>? = nil
    var small = false

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(label).font(.system(size: 11)).foregroundStyle(Theme.ink3).lineLimit(1)
            Text(value)
                .lineLimit(1)
                .font(Theme.mono(small ? 13 : 17, .semibold))
                .foregroundStyle(dim ? Theme.ink4 : Theme.ink)
                .contentTransition(.identity)
            Meter(fill: fill, centred: centred, range: range, dim: dim)
        }
        .padding(.horizontal, 12).padding(.vertical, 9)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.plate)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(label)
        .accessibilityValue(value)
    }
}

private struct Meter: View {
    let fill: Double
    let centred: Bool
    let range: ClosedRange<UInt16>?
    let dim: Bool

    var body: some View {
        GeometryReader { g in
            let w = g.size.width
            ZStack(alignment: .leading) {
                Rectangle().fill(Theme.rule)
                if let r = range, !centred {
                    // the stretch of travel seen this session
                    let a = Double(r.lowerBound) / 65535, b = Double(r.upperBound) / 65535
                    Rectangle().fill(Theme.ink4.opacity(0.6)).frame(width: max(1, (b - a) * w)).offset(x: a * w)
                }
                if centred {
                    let x = max(-1, min(1, fill))
                    Rectangle().fill(dim ? Theme.ink4 : Theme.live)
                        .frame(width: abs(x) * w / 2)
                        .offset(x: x >= 0 ? w / 2 : w / 2 - abs(x) * w / 2)
                    Rectangle().fill(Theme.ink3).frame(width: 1).offset(x: w / 2)
                } else {
                    Rectangle().fill(dim ? Theme.ink4 : Theme.live).frame(width: max(0, min(1, fill)) * w)
                }
            }
        }
        .frame(height: 3)
    }
}
