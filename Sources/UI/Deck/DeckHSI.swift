import SwiftUI

/// The compass, glass-cockpit style: a rose that turns with the aircraft, the heading bug in cyan, a magenta
/// pointer to the next waypoint, a track mark, and the wind.
struct DeckHSI: View {
    let fast: () -> SimData?
    /// Arc: only the top of the rose, centred low, for a short slot.
    var arc = false
    @Environment(\.deckScale) private var sc
    @State private var smooth = DeckSmoother()

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60)) { tl in
            let d = smooth.step(fast(), now: tl.date.timeIntervalSinceReferenceDate)
            Canvas { c, size in HSIPainter(d: d, size: size, s: sc, arc: arc).draw(&c) }
                .accessibilityValue(d.map { String(format: "Heading %.0f", $0.heading) } ?? "No data")
        }
        .background(Deck.glass)
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Deck.rule))
        .accessibilityElement()
        .accessibilityLabel("Compass")
    }
}

private struct HSIPainter {
    let d: SimData?
    let size: CGSize
    let s: CGFloat
    var arc = false

    private func text(_ c: inout GraphicsContext, _ str: String, _ p: CGPoint, _ sz: CGFloat, _ w: Font.Weight = .semibold,
                      _ col: Color = Deck.white, anchor: UnitPoint = .center) {
        DeckTexts.draw(&c, str, size: sz * s, weight: w, color: col, at: p, anchor: anchor)
    }

    /// Screen angle for a compass bearing on a rose turned so `hdg` is at the top.
    private func pt(_ ctr: CGPoint, _ r: CGFloat, _ bearing: Double, _ hdg: Double) -> CGPoint {
        let a = (bearing - hdg - 90) * .pi / 180
        return CGPoint(x: ctr.x + cos(a) * r, y: ctr.y + sin(a) * r)
    }

    func draw(_ c: inout GraphicsContext) {
        let top = 30 * s
        let R = arc ? min(size.width / 2 - 14 * s, size.height - top - 22 * s)
                    : min(size.width / 2, (size.height - top) / 2) - 16 * s
        let ctr = arc ? CGPoint(x: size.width / 2, y: top + 14 * s + R)
                      : CGPoint(x: size.width / 2, y: top + (size.height - top) / 2 + 4 * s)
        guard R > 30 else { return }
        let hdg = d?.heading ?? 0
        // magnetic = true − variation; the aircraft's own two headings give the variation here
        let vari = d.flatMap { d in d.hdgTrue.map { $0 - d.heading } } ?? 0
        let ink = d == nil ? Deck.dim : Deck.white

        c.fill(Path(ellipseIn: CGRect(x: ctr.x - R, y: ctr.y - R, width: R * 2, height: R * 2)), with: .color(Color(hex: 0x0B0E10)))
        for deg in stride(from: 0, to: 360, by: 5) {
            let long = deg % 10 == 0
            var p = Path()
            p.move(to: pt(ctr, R, Double(deg), hdg))
            p.addLine(to: pt(ctr, R - (long ? 12 : 7) * s, Double(deg), hdg))
            c.stroke(p, with: .color(ink), lineWidth: long ? 1.6 : 1)
            if deg % 30 == 0 {
                let label: String = switch deg { case 0: "N"; case 90: "E"; case 180: "S"; case 270: "W"; default: String(deg / 10) }
                text(&c, label, pt(ctr, R - 26 * s, Double(deg), hdg), deg % 90 == 0 ? 15 : 13, .bold, ink)
            }
        }

        // lubber line and heading readout
        var lub = Path()
        lub.move(to: CGPoint(x: ctr.x, y: ctr.y - R + 1))
        lub.addLine(to: CGPoint(x: ctr.x - 7 * s, y: ctr.y - R - 11 * s))
        lub.addLine(to: CGPoint(x: ctr.x + 7 * s, y: ctr.y - R - 11 * s))
        lub.closeSubpath()
        c.fill(lub, with: .color(Deck.white))
        let box = CGRect(x: ctr.x - 32 * s, y: 4 * s, width: 64 * s, height: 22 * s)
        c.fill(Path(roundedRect: box, cornerRadius: 3), with: .color(.black))
        c.stroke(Path(roundedRect: box, cornerRadius: 3), with: .color(.white.opacity(0.75)), lineWidth: 1)
        let h = Int(hdg.rounded()) % 360
        text(&c, d == nil ? "–" : String(format: "%03d°", h == 0 ? 360 : h), CGPoint(x: box.midX, y: box.midY), 14, .bold)

        guard let d else { return }

        // heading bug: a cyan notch on the rim
        let bug = d.apHeadingBug
        var b = Path()
        let a = (bug - hdg - 90) * .pi / 180
        let n = CGPoint(x: cos(a), y: sin(a)), t = CGPoint(x: -sin(a), y: cos(a))
        func q(_ r: CGFloat, _ off: CGFloat) -> CGPoint { CGPoint(x: ctr.x + n.x * r + t.x * off, y: ctr.y + n.y * r + t.y * off) }
        b.move(to: q(R - 1, -8 * s)); b.addLine(to: q(R + 8 * s, -8 * s)); b.addLine(to: q(R + 8 * s, 8 * s))
        b.addLine(to: q(R - 1, 8 * s)); b.addLine(to: q(R - 1, 4 * s)); b.addLine(to: q(R + 4 * s, 0))
        b.addLine(to: q(R - 1, -4 * s)); b.closeSubpath()
        c.fill(b, with: .color(Deck.cyan))

        // the next waypoint: a magenta pointer through the middle
        if let brg = d.wpBrg, !d.wpNext.isEmpty {
            let mag = brg - vari
            let tip = pt(ctr, R - 30 * s, mag, hdg), tail = pt(ctr, R - 30 * s, mag + 180, hdg)
            var line = Path(); line.move(to: tail); line.addLine(to: tip)
            c.stroke(line, with: .color(Deck.magenta), lineWidth: 3 * s)
            let back = pt(ctr, R - 48 * s, mag, hdg)
            let side = CGPoint(x: (tip.y - back.y) * 0.5, y: -(tip.x - back.x) * 0.5)
            var head = Path()
            head.move(to: tip)
            head.addLine(to: CGPoint(x: back.x + side.x, y: back.y + side.y))
            head.addLine(to: CGPoint(x: back.x - side.x, y: back.y - side.y))
            head.closeSubpath()
            c.fill(head, with: .color(Deck.magenta))
        }

        // track: a small magenta diamond on the rim
        if let trk = d.track {
            let p = pt(ctr, R - 7 * s, trk - vari, hdg)
            var dm = Path()
            dm.move(to: CGPoint(x: p.x, y: p.y - 6 * s)); dm.addLine(to: CGPoint(x: p.x + 5 * s, y: p.y))
            dm.addLine(to: CGPoint(x: p.x, y: p.y + 6 * s)); dm.addLine(to: CGPoint(x: p.x - 5 * s, y: p.y)); dm.closeSubpath()
            c.fill(dm, with: .color(Deck.magenta))
        }

        // the aircraft in the middle
        var plane = Path()
        let u = 9 * s
        plane.move(to: CGPoint(x: ctr.x, y: ctr.y - u * 1.6)); plane.addLine(to: CGPoint(x: ctr.x, y: ctr.y + u * 1.6))
        plane.move(to: CGPoint(x: ctr.x - u * 1.6, y: ctr.y - u * 0.1)); plane.addLine(to: CGPoint(x: ctr.x + u * 1.6, y: ctr.y - u * 0.1))
        plane.move(to: CGPoint(x: ctr.x - u * 0.7, y: ctr.y + u * 1.4)); plane.addLine(to: CGPoint(x: ctr.x + u * 0.7, y: ctr.y + u * 1.4))
        c.stroke(plane, with: .color(Deck.white), style: StrokeStyle(lineWidth: 2.6 * s, lineCap: .round))

        // corners: selected heading, the waypoint, the wind
        text(&c, "HDG", CGPoint(x: 10 * s, y: 12 * s), 10, .bold, Deck.label, anchor: .leading)
        text(&c, String(format: "%03.0f°", bug == 0 ? 360 : bug), CGPoint(x: 42 * s, y: 12 * s), 13, .bold, Deck.cyan, anchor: .leading)
        if !d.wpNext.isEmpty, let brg = d.wpBrg {
            text(&c, d.wpNext, CGPoint(x: size.width - 10 * s, y: 12 * s), 13, .bold, Deck.magenta, anchor: .trailing)
            text(&c, String(format: "%03.0f°", brg - vari), CGPoint(x: size.width - 10 * s, y: 28 * s), 11.5, .semibold,
                 Deck.white, anchor: .trailing)
        }
        if d.windKt >= 1 && !arc {
            let wy = size.height - 14 * s
            var arrow = c
            arrow.translateBy(x: 18 * s, y: wy)
            arrow.rotate(by: .degrees(d.windFrom + 180 - (vari + hdg)))
            var ar = Path()
            ar.move(to: CGPoint(x: 0, y: -8 * s)); ar.addLine(to: CGPoint(x: 0, y: 8 * s))
            ar.move(to: CGPoint(x: -4 * s, y: -3 * s)); ar.addLine(to: CGPoint(x: 0, y: -8 * s)); ar.addLine(to: CGPoint(x: 4 * s, y: -3 * s))
            arrow.stroke(ar, with: .color(Deck.white), style: StrokeStyle(lineWidth: 2 * s, lineCap: .round, lineJoin: .round))
            text(&c, String(format: "%03.0f° %.0f KT", d.windFrom, d.windKt), CGPoint(x: 32 * s, y: wy), 11, .semibold,
                 Deck.white, anchor: .leading)
        }
        if d.groundKt > 0 && !arc {
            text(&c, String(format: "GS %.0f KT", d.groundKt), CGPoint(x: size.width - 10 * s, y: size.height - 14 * s), 11,
                 .semibold, Deck.white, anchor: .trailing)
        }
    }
}

/// The big display without a map: a full-size attitude over the compass, sized to keep their shapes.
struct DeckPFD: View {
    let fast: () -> SimData?
    var note: String?
    @Environment(\.deckScale) private var sc

    var body: some View {
        GeometryReader { g in
            let w = min(g.size.width, g.size.height * 1.05)
            VStack(spacing: 8 * sc) {
                DeckADI(fast: fast).frame(width: w, height: g.size.height * 0.56)
                DeckHSI(fast: fast).frame(width: w * 0.62).frame(maxHeight: .infinity)
            }
            .frame(width: g.size.width, height: g.size.height)
            .overlay(alignment: .bottomLeading) {
                if let note {
                    Text(note).deckSys(11.5, .medium).foregroundStyle(Deck.label)
                        .padding(.horizontal, 10 * sc).padding(.vertical, 7 * sc)
                        .background(RoundedRectangle(cornerRadius: 6).fill(Color.black.opacity(0.6)))
                        .frame(maxWidth: 260 * sc, alignment: .leading)
                }
            }
        }
        .padding(8 * sc)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Deck.bezel))
    }
}
