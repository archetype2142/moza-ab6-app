import SwiftUI

/// The stick seen from above: rings at quarter travel, a fading trail of the last second, the amber knob.
/// Up is forward (push), as you'd see it looking down at your hand.
struct StickPlot: View {
    var model: AppModel
    /// Where the centre spring pulls to, drawn as a hollow ring when force is on.
    var springCenter: CGPoint? = nil
    var compact = false
    /// Called with a point on the plot (-1…1 each way, + right and + back) while the user clicks or drags.
    var onPick: ((Double, Double) -> Void)? = nil

    var body: some View {
        Canvas(rendersAsynchronously: false) { ctx, size in
            let side = min(size.width, size.height)
            let rect = CGRect(x: (size.width - side) / 2, y: (size.height - side) / 2, width: side, height: side)
            let inner = rect.insetBy(dx: compact ? 10 : 18, dy: compact ? 10 : 18)
            let mid = CGPoint(x: inner.midX, y: inner.midY)
            func pt(_ x: Double, _ y: Double) -> CGPoint {
                CGPoint(x: mid.x + x * inner.width / 2, y: mid.y + y * inner.height / 2)
            }

            ctx.fill(Path(roundedRect: rect, cornerRadius: 6), with: .color(Theme.plate))
            ctx.stroke(Path(roundedRect: rect.insetBy(dx: 0.5, dy: 0.5), cornerRadius: 6), with: .color(Theme.rule), lineWidth: 1)

            // rings at 25 / 50 / 75 / 100 % travel
            for (i, f) in [0.25, 0.5, 0.75, 1.0].enumerated() {
                let r = CGRect(x: mid.x - inner.width / 2 * f, y: mid.y - inner.height / 2 * f, width: inner.width * f, height: inner.height * f)
                ctx.stroke(Path(ellipseIn: r), with: .color(i == 3 ? Theme.rule : Theme.ruleSoft), lineWidth: 1)
            }
            var cross = Path()
            cross.move(to: CGPoint(x: mid.x, y: inner.minY)); cross.addLine(to: CGPoint(x: mid.x, y: inner.maxY))
            cross.move(to: CGPoint(x: inner.minX, y: mid.y)); cross.addLine(to: CGPoint(x: inner.maxX, y: mid.y))
            ctx.stroke(cross, with: .color(Theme.rule), lineWidth: 1)

            if !compact {
                for (s, p) in [("Forward", CGPoint(x: mid.x, y: rect.minY + 9)), ("Back", CGPoint(x: mid.x, y: rect.maxY - 9)),
                               ("L", CGPoint(x: rect.minX + 9, y: mid.y)), ("R", CGPoint(x: rect.maxX - 9, y: mid.y))] {
                    ctx.draw(Text(s).font(.system(size: 10.5, weight: .medium)).foregroundColor(Theme.ink4), at: p)
                }
            }

            guard model.connected else { return }

            if let c = springCenter {
                let p = pt(c.x, c.y)
                ctx.stroke(Path(ellipseIn: CGRect(x: p.x - 9, y: p.y - 9, width: 18, height: 18)), with: .color(Theme.ink3), lineWidth: 1.5)
            }

            // trail: older segments fade out
            let trail = model.trail
            if trail.count > 2, let newest = trail.last?.t {
                for i in 1..<trail.count {
                    let age = newest - trail[i].t
                    let a = max(0, 1 - age / 0.9)
                    var seg = Path()
                    seg.move(to: pt(trail[i - 1].x, trail[i - 1].y))
                    seg.addLine(to: pt(trail[i].x, trail[i].y))
                    ctx.stroke(seg, with: .color(Theme.live.opacity(0.45 * a)), style: StrokeStyle(lineWidth: compact ? 2 : 3, lineCap: .round))
                }
            }

            let s = model.state
            let k = pt(s.normalized(0), s.normalized(1))
            // guide lines from the knob to the rim
            var guide = Path()
            guide.move(to: CGPoint(x: k.x, y: inner.minY)); guide.addLine(to: CGPoint(x: k.x, y: inner.maxY))
            guide.move(to: CGPoint(x: inner.minX, y: k.y)); guide.addLine(to: CGPoint(x: inner.maxX, y: k.y))
            ctx.stroke(guide, with: .color(Theme.live.opacity(0.16)), lineWidth: 1)

            let r: CGFloat = compact ? 7 : 12
            var shadow = ctx
            shadow.addFilter(.shadow(color: .black.opacity(0.6), radius: 6, x: 0, y: 2))
            shadow.fill(Path(ellipseIn: CGRect(x: k.x - r, y: k.y - r, width: r * 2, height: r * 2)), with: .color(Theme.live))
        }
        .aspectRatio(1, contentMode: .fit)
        .overlay {
            if let onPick {
                GeometryReader { g in
                    Color.clear
                        .contentShape(Rectangle())
                        .gesture(DragGesture(minimumDistance: 0).onChanged { v in
                            let side = min(g.size.width, g.size.height), inset: CGFloat = compact ? 10 : 18
                            let ox = (g.size.width - side) / 2 + inset, oy = (g.size.height - side) / 2 + inset
                            let w = side - inset * 2
                            onPick(Double((v.location.x - ox) / w * 2 - 1), Double((v.location.y - oy) / w * 2 - 1))
                        })
                }
            }
        }
        .accessibilityElement()
        .accessibilityLabel("Stick position")
        .accessibilityValue("Roll \(percent(model.state.normalized(0))), pitch \(percent(model.state.normalized(1)))")
    }
}

/// The 8-way hat as a ring of segments; the pressed direction lights.
struct HatRose: View {
    let hat: Int?
    var body: some View {
        Canvas { ctx, size in
            let c = CGPoint(x: size.width / 2, y: size.height / 2)
            let ro = min(size.width, size.height) / 2 - 1, ri = ro * 0.52
            for i in 0..<8 {
                let a0 = Angle.degrees(Double(i) * 45 - 90 - 19), a1 = Angle.degrees(Double(i) * 45 - 90 + 19)
                var p = Path()
                p.addArc(center: c, radius: ro, startAngle: a0, endAngle: a1, clockwise: false)
                p.addArc(center: c, radius: ri, startAngle: a1, endAngle: a0, clockwise: true)
                p.closeSubpath()
                ctx.fill(p, with: .color(hat == i ? Theme.live : Theme.ruleSoft))
            }
            let dot = ri * 0.42
            ctx.fill(Path(ellipseIn: CGRect(x: c.x - dot, y: c.y - dot, width: dot * 2, height: dot * 2)),
                     with: .color(hat == nil ? Theme.ink3 : Theme.ruleSoft))
        }
        .frame(width: 44, height: 44)
        .accessibilityLabel("Hat")
        .accessibilityValue(hat.map { hatWords($0) } ?? "Centred")
    }
}

func hatWords(_ h: Int) -> String {
    ["Up", "Up right", "Right", "Down right", "Down", "Down left", "Left", "Up left"][h]
}
