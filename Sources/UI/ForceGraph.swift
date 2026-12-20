import SwiftUI
import TrimCore

/// The live force graph: the last 10 s of Trim's force on roll and pitch, and what's making it right now. Reads
/// trim-core's rings at 30 Hz while it's on screen (TimelineView stops when it isn't).
struct ForceGraph: View {
    let bridge: CoreBridge

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1.0 / 30)) { _ in
            let t = bridge.forceTrace()
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 16) {
                    key("Roll", t.roll.last, Theme.ink2)
                    key("Pitch", t.pitch.last, Theme.live)
                    Spacer()
                    Text("last 10 s").font(Theme.mono(11)).foregroundStyle(Theme.ink4)
                }
                plot(t).frame(height: 120)
                sources(t)
            }
            .padding(16)
            .background(Theme.plate)
            .clipShape(RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.ruleSoft))
        }
    }

    private func key(_ name: String, _ v: Float?, _ c: Color) -> some View {
        HStack(spacing: 6) {
            Rectangle().fill(c).frame(width: 10, height: 2)
            Text(name).font(.system(size: 12)).foregroundStyle(Theme.ink3)
            Text(num(Double(v ?? 0))).font(Theme.mono(12, .semibold)).foregroundStyle(Theme.ink)
        }
    }

    /// Newest at the right edge; ±1 is full force, the plot shows ±1.2.
    private func plot(_ t: ForceTrace) -> some View {
        Canvas { ctx, size in
            let mid = size.height / 2, half = size.height / 2 / 1.2
            func y(_ v: Float) -> CGFloat { mid - CGFloat(max(-1.2, min(1.2, v))) * half }
            for v: Float in [-1, 1] {
                var p = Path(); p.move(to: CGPoint(x: 0, y: y(v))); p.addLine(to: CGPoint(x: size.width, y: y(v)))
                ctx.stroke(p, with: .color(Theme.rule), style: StrokeStyle(lineWidth: 1, dash: [3, 4]))
            }
            var axis = Path(); axis.move(to: CGPoint(x: 0, y: mid)); axis.addLine(to: CGPoint(x: size.width, y: mid))
            ctx.stroke(axis, with: .color(Color(hex: 0x3A4145)), lineWidth: 1)
            let span = 10.0 / t.period, step = size.width / CGFloat(span - 1)
            func line(_ vs: [Float], _ c: Color) {
                guard vs.count > 1 else { return }
                let x0 = size.width - CGFloat(vs.count - 1) * step
                var p = Path()
                for (i, v) in vs.enumerated() {
                    let pt = CGPoint(x: x0 + CGFloat(i) * step, y: y(v))
                    if i == 0 { p.move(to: pt) } else { p.addLine(to: pt) }
                }
                ctx.stroke(p, with: .color(c), lineWidth: 1.5)
            }
            line(t.roll, Theme.ink2)
            line(t.pitch, Theme.live)
        }
        .background(Theme.well)
        .clipShape(RoundedRectangle(cornerRadius: 4))
        .accessibilityLabel("Trim's force over the last 10 seconds")
    }

    private func sources(_ t: ForceTrace) -> some View {
        let active = t.sources.filter { abs($0.x) >= 0.005 || abs($0.y) >= 0.005 }
        return VStack(alignment: .leading, spacing: 4) {
            if active.isEmpty {
                Text("Nothing pushing right now.").font(.system(size: 12)).foregroundStyle(Theme.ink4)
            }
            ForEach(active, id: \.name) { s in
                HStack {
                    Text(s.name).font(.system(size: 12)).foregroundStyle(Theme.ink2)
                    Spacer()
                    Text("roll \(num(s.x))  pitch \(num(s.y))").font(Theme.mono(11.5)).foregroundStyle(Theme.ink)
                }
            }
        }
    }

    private func num(_ v: Double) -> String {
        String(format: "%+.2f", v).replacingOccurrences(of: "-", with: "−")
    }
}
