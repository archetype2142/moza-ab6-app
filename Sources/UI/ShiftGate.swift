import TrimCore
import SwiftUI

func gearLabel(_ g: Int) -> String { g < 0 ? "R" : g == 0 ? "N" : "\(g)" }

/// The shifter's gate, drawn from where each gear really sits (learned from the driver's own shifting) or, until
/// then, the layout's usual pattern in dashes. The lever is the amber dot; the gear that's in lights up.
struct ShiftGate: View {
    var model: AppModel
    var shifter: TrimCore.ShifterView
    var compact = false

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 60)) { _ in
            Canvas { c, size in draw(&c, size, lever: model.rawXY) }
        }
        .accessibilityElement()
        .accessibilityLabel("Shift gate, \(shifter.layoutName)")
        .accessibilityValue(shifter.gear == 0 ? "Neutral" : shifter.gear < 0 ? "Reverse" : "Gear \(shifter.gear)")
    }

    private func draw(_ c: inout GraphicsContext, _ size: CGSize, lever: SIMD2<Double>) {
        let side = min(size.width, size.height)
        let inset: CGFloat = compact ? 14 : 22
        let box = CGRect(x: (size.width - side) / 2, y: (size.height - side) / 2, width: side, height: side)
        let w = side - inset * 2
        func pt(_ x: Double, _ y: Double) -> CGPoint {
            CGPoint(x: box.minX + inset + CGFloat((x + 1) / 2) * w, y: box.minY + inset + CGFloat((y + 1) / 2) * w)
        }
        c.fill(Path(roundedRect: box, cornerRadius: 10), with: .color(Theme.well))

        let slots = shifter.slots
        let channel = compact ? 10.0 : 16.0
        let knob = compact ? 22.0 : 34.0
        let gateStroke = StrokeStyle(lineWidth: channel, lineCap: .round, lineJoin: .round)
        let plate = Theme.rule

        if shifter.sequential {
            var p = Path()
            p.move(to: pt(0, -0.62)); p.addLine(to: pt(0, 0.62))
            c.stroke(p, with: .color(plate), style: gateStroke)
            label(&c, "−", at: pt(0, -0.78), size: compact ? 13 : 17, color: Theme.ink3)
            label(&c, "+", at: pt(0, 0.78), size: compact ? 13 : 17, color: Theme.ink3)
            label(&c, gearLabel(Int(shifter.gear)), at: pt(0.45, 0), size: compact ? 26 : 44, color: Theme.live, weight: .semibold)
        } else if !slots.isEmpty {
            // the neutral rail, between the top and bottom rows, and a channel from it to each slot
            let tops = slots.filter { $0.y < 0 }.map(\.y), bottoms = slots.filter { $0.y >= 0 }.map(\.y)
            let railY = ((tops.max() ?? -0.7) + (bottoms.min() ?? 0.7)) / 2
            let xs = slots.map(\.x)
            var rail = Path()
            rail.move(to: pt(xs.min() ?? -0.6, railY)); rail.addLine(to: pt(xs.max() ?? 0.6, railY))
            for s in slots {
                rail.move(to: pt(s.x, railY)); rail.addLine(to: pt(s.x, s.y))
            }
            c.stroke(rail, with: .color(plate), style: gateStroke)

            for s in slots {
                let on = Int(s.gear) == Int(shifter.gear)
                let r = CGRect(x: pt(s.x, s.y).x - knob / 2, y: pt(s.x, s.y).y - knob / 2, width: knob, height: knob)
                let circle = Path(ellipseIn: r)
                if on {
                    c.fill(circle, with: .color(Theme.live))
                } else {
                    c.fill(circle, with: .color(Theme.plate))
                    c.stroke(circle, with: .color(s.learned ? Theme.ink3 : Theme.ink4),
                             style: StrokeStyle(lineWidth: 1.2, dash: s.learned ? [] : [3, 3]))
                }
                label(&c, gearLabel(Int(s.gear)), at: CGPoint(x: r.midX, y: r.midY), size: compact ? 11 : 15,
                      color: on ? Theme.stripInk : (s.learned ? Theme.ink : Theme.ink3), weight: .semibold)
            }
        }

        // the lever
        let p = pt(max(-1, min(1, lever.x)), max(-1, min(1, lever.y)))
        let d: CGFloat = compact ? 9 : 13
        c.fill(Path(ellipseIn: CGRect(x: p.x - d, y: p.y - d, width: d * 2, height: d * 2)), with: .color(Theme.live.opacity(0.18)))
        c.fill(Path(ellipseIn: CGRect(x: p.x - d / 2, y: p.y - d / 2, width: d, height: d)), with: .color(Theme.live))
    }

    private func label(_ c: inout GraphicsContext, _ s: String, at p: CGPoint, size: CGFloat, color: Color,
                       weight: Font.Weight = .medium) {
        c.draw(Text(s).font(.system(size: size, weight: weight, design: .monospaced)).foregroundStyle(color), at: p)
    }
}

/// The Force page's right side while the base is a gear shifter: the gate, live, and what's known about it.
struct ShifterPanel: View {
    @Bindable var model: AppModel
    var shifter: TrimCore.ShifterView

    private var learned: Int { shifter.slots.filter(\.learned).count }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 3) {
                    SectionLabel(text: "Gate")
                    Text(shifter.layoutName).font(.system(size: 13, weight: .medium)).foregroundStyle(Theme.ink2)
                }
                Spacer()
                Text(gearLabel(Int(shifter.gear)))
                    .font(Theme.mono(40, .semibold))
                    .foregroundStyle(shifter.gear == 0 ? Theme.ink4 : Theme.live)
                    .contentTransition(.numericText())
                    .animation(.snappy(duration: 0.15), value: shifter.gear)
                    .accessibilityLabel(shifter.gear == 0 ? "Neutral" : shifter.gear < 0 ? "Reverse" : "Gear \(shifter.gear)")
            }
            ShiftGate(model: model, shifter: shifter)
                .aspectRatio(1, contentMode: .fit)
            Text(caption)
                .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                if learned > 0 && !shifter.sequential {
                    Button("Forget this gate") { model.forgetGate(Int(shifter.layout)) }
                        .buttonStyle(.link).font(.system(size: 12))
                        .help("Draw the gate from the layout's name again, and re-learn it as you shift")
                }
                Spacer()
                Button {
                    model.practiceMode = .drive
                    model.openPractice += 1
                } label: {
                    Label("Drive", systemImage: "car.side").labelStyle(.titleAndIcon)
                }
                .controlSize(.large)
                .help("Practice shifting in a car, with the engine and road coming through the lever")
            }
            Spacer(minLength: 0)
        }
        .padding(22)
    }

    private var caption: String {
        if shifter.sequential {
            return "Push forward to shift down, pull back to shift up. The base sends each as a button press."
        }
        let total = shifter.slots.count
        if learned == total {
            return "Drawn from where your own shifting found every gear. Pick another layout to see its gate."
        }
        let pattern = shifter.patternVouched
            ? "MOZA's drawing for this layout"
            : "The usual pattern for a layout with this name"
        return "\(pattern), dashed until you shift into each gear and the gate draws itself from where the lever really sits: \(learned) of \(total) found."
    }
}
