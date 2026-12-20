import SwiftUI

/// A standby attitude display: sky and earth, pitch ladder, bank scale, speed tape on the left, altitude tape on
/// the right, heading below. MSFS gives pitch negative nose up and bank positive left wing down.
struct DeckADI: View {
    let fast: () -> SimData?
    @Environment(\.deckScale) private var sc
    @State private var smooth = DeckSmoother()

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60)) { tl in
            let d = smooth.step(fast(), now: tl.date.timeIntervalSinceReferenceDate)
            Canvas { c, size in ADIPainter(d: d, size: size, s: sc).draw(&c) }
                .accessibilityValue(d.map {
                    String(format: "Pitch %.0f, bank %.0f, %.0f knots, %.0f feet", -$0.pitch, $0.bank, $0.ias, $0.altFt)
                } ?? "No data")
        }
            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Deck.rule))
            .accessibilityElement()
            .accessibilityLabel("Attitude")
    }
}

/// Packets come 30–60 times a second; the display draws every frame. This glides each moving value toward the
/// newest packet over a few hundredths of a second, so the horizon turns smoothly instead of in steps.
final class DeckSmoother {
    private var cur: SimData?
    private var last = 0.0

    func step(_ target: SimData?, now: Double) -> SimData? {
        guard var t = target else { cur = nil; return nil }
        let dt = min(0.1, max(0, now - last))
        last = now
        guard let c = cur else { cur = t; return t }
        let a = 1 - exp(-dt / 0.04)
        func glide(_ from: Double, _ to: Double) -> Double { from + (to - from) * a }
        func glideAngle(_ from: Double, _ to: Double) -> Double {
            var diff = (to - from).truncatingRemainder(dividingBy: 360)
            if diff > 180 { diff -= 360 } else if diff < -180 { diff += 360 }
            var v = from + diff * a
            if v < 0 { v += 360 } else if v >= 360 { v -= 360 }
            return v
        }
        t.pitch = glide(c.pitch, t.pitch)
        t.bank = glide(c.bank, t.bank)
        t.heading = glideAngle(c.heading, t.heading)
        if let h = t.hdgTrue, let ch = c.hdgTrue { t.hdgTrue = glideAngle(ch, h) }
        if let k = t.track, let ck = c.track { t.track = glideAngle(ck, k) }
        t.ias = glide(c.ias, t.ias)
        t.altFt = glide(c.altFt, t.altFt)
        t.vs = glide(c.vs, t.vs)
        t.g = glide(c.g, t.g)
        cur = t
        return t
    }
}

private struct ADIPainter {
    let d: SimData?
    let size: CGSize
    var s: CGFloat = 1

    private var tapeW: CGFloat { max(58 * s, min(size.width * 0.2, 120 * s)) }
    private var att: CGRect { CGRect(x: tapeW, y: 0, width: size.width - tapeW * 2 - 4, height: size.height) }

    func draw(_ c: inout GraphicsContext) {
        c.fill(Path(CGRect(origin: .zero, size: size)), with: .color(Deck.glass))
        attitude(&c)
        speedTape(&c)
        altTape(&c)
        vsi(&c)
    }

    private func text(_ c: inout GraphicsContext, _ s: String, _ p: CGPoint, size: CGFloat = 12, weight: Font.Weight = .semibold,
                      color: Color = Deck.white, anchor: UnitPoint = .center) {
        DeckTexts.draw(&c, s, size: size * self.s, weight: weight, color: color, at: p, anchor: anchor)
    }

    // MARK: attitude

    private func attitude(_ c: inout GraphicsContext) {
        let r = att
        let ctr = CGPoint(x: r.midX, y: r.midY + r.height * 0.04)
        let ppd = r.height / 44            // pixels per degree of pitch
        let pitchUp = -(d?.pitch ?? 0)
        let bank = d?.bank ?? 0            // + left wing down: the world turns clockwise

        var w = c
        w.clip(to: Path(r))
        w.translateBy(x: ctr.x, y: ctr.y)
        w.rotate(by: .degrees(bank))
        w.translateBy(x: 0, y: pitchUp * ppd)
        let big: CGFloat = 2000
        let skyCol = d == nil ? Color(hex: 0x1A2533) : Deck.sky
        let earthCol = d == nil ? Color(hex: 0x2A2118) : Deck.earth
        w.fill(Path(CGRect(x: -big, y: -big, width: big * 2, height: big)),
               with: .linearGradient(Gradient(colors: [skyCol.opacity(0.75), skyCol]), startPoint: CGPoint(x: 0, y: -r.height),
                                     endPoint: .zero))
        w.fill(Path(CGRect(x: -big, y: 0, width: big * 2, height: big)),
               with: .linearGradient(Gradient(colors: [earthCol, earthCol.opacity(0.8)]), startPoint: .zero,
                                     endPoint: CGPoint(x: 0, y: r.height)))
        var horizon = Path(); horizon.move(to: CGPoint(x: -big, y: 0)); horizon.addLine(to: CGPoint(x: big, y: 0))
        w.stroke(horizon, with: .color(.white), lineWidth: 1.5)

        // pitch ladder, clipped to a window round the centre
        var ladder = w
        ladder.clip(to: Path(ellipseIn: CGRect(x: -r.width * 0.36, y: -pitchUp * ppd - r.height * 0.36,
                                               width: r.width * 0.72, height: r.height * 0.62)))
        let lo = max(-90, ((pitchUp - 25) / 2.5).rounded(.down) * 2.5), hi = min(90, ((pitchUp + 25) / 2.5).rounded(.up) * 2.5)
        for step in stride(from: lo, through: hi, by: 2.5) where step != 0 {
            let y = -step * ppd
            let major = step.truncatingRemainder(dividingBy: 10) == 0
            let mid = step.truncatingRemainder(dividingBy: 5) == 0
            let half = major ? r.width * 0.16 : mid ? r.width * 0.08 : r.width * 0.04
            var p = Path(); p.move(to: CGPoint(x: -half, y: y)); p.addLine(to: CGPoint(x: half, y: y))
            ladder.stroke(p, with: .color(.white), lineWidth: major ? 1.4 : 1)
            if major {
                let label = String(Int(abs(step)))
                DeckTexts.draw(&ladder, label, size: 10.5 * s, color: .white, at: CGPoint(x: -half - 11, y: y))
                DeckTexts.draw(&ladder, label, size: 10.5 * s, color: .white, at: CGPoint(x: half + 11, y: y))
            }
        }

        // bank scale: fixed arc and ticks; the pointer turns with the world
        let rad = min(r.width, r.height) * 0.4
        var arc = Path()
        arc.addArc(center: ctr, radius: rad, startAngle: .degrees(-150), endAngle: .degrees(-30), clockwise: false)
        c.stroke(arc, with: .color(.white.opacity(0.9)), lineWidth: 1.2)
        for a in [-60.0, -45, -30, -20, -10, 10, 20, 30, 45, 60] {
            let t = (a - 90) * .pi / 180
            let len: CGFloat = abs(a) == 30 || abs(a) == 60 ? 11 : 7
            var p = Path()
            p.move(to: CGPoint(x: ctr.x + cos(t) * rad, y: ctr.y + sin(t) * rad))
            p.addLine(to: CGPoint(x: ctr.x + cos(t) * (rad + len), y: ctr.y + sin(t) * (rad + len)))
            c.stroke(p, with: .color(.white), lineWidth: 1.4)
        }
        var zero = Path()
        zero.move(to: CGPoint(x: ctr.x, y: ctr.y - rad - 1))
        zero.addLine(to: CGPoint(x: ctr.x - 6, y: ctr.y - rad - 11))
        zero.addLine(to: CGPoint(x: ctr.x + 6, y: ctr.y - rad - 11))
        zero.closeSubpath()
        c.fill(zero, with: .color(.white))
        var ptr = c
        ptr.translateBy(x: ctr.x, y: ctr.y)
        ptr.rotate(by: .degrees(bank))
        var tri = Path()
        tri.move(to: CGPoint(x: 0, y: -rad + 1))
        tri.addLine(to: CGPoint(x: -7, y: -rad + 12))
        tri.addLine(to: CGPoint(x: 7, y: -rad + 12))
        tri.closeSubpath()
        ptr.fill(tri, with: .color(Deck.white))

        // the aircraft: fixed yellow wings and dot
        let wing = r.width * 0.15
        for s in [-1.0, 1.0] {
            var p = Path()
            p.move(to: CGPoint(x: ctr.x + s * (wing + 22), y: ctr.y))
            p.addLine(to: CGPoint(x: ctr.x + s * 22, y: ctr.y))
            p.addLine(to: CGPoint(x: ctr.x + s * 22, y: ctr.y + 7))
            c.stroke(p, with: .color(.black.opacity(0.6)), style: StrokeStyle(lineWidth: 5.5, lineCap: .round, lineJoin: .round))
            c.stroke(p, with: .color(Deck.symbol), style: StrokeStyle(lineWidth: 3.5, lineCap: .round, lineJoin: .round))
        }
        c.fill(Path(ellipseIn: CGRect(x: ctr.x - 4, y: ctr.y - 4, width: 8, height: 8)), with: .color(Deck.symbol))

        // G and heading along the bottom
        if let d {
            let hdg = Int(d.heading.rounded()) % 360
            let box = CGRect(x: r.midX - 30 * s, y: r.maxY - 26 * s, width: 60 * s, height: 20 * s)
            c.fill(Path(roundedRect: box, cornerRadius: 3), with: .color(.black.opacity(0.85)))
            c.stroke(Path(roundedRect: box, cornerRadius: 3), with: .color(.white.opacity(0.7)), lineWidth: 1)
            text(&c, String(format: "%03d°", hdg == 0 ? 360 : hdg), CGPoint(x: box.midX, y: box.midY), size: 13)
            let gCol = d.g > 4 || d.g < -1 ? Deck.amber : Deck.white
            text(&c, String(format: "G %.1f", d.g), CGPoint(x: r.minX + 8, y: r.maxY - 16), size: 11.5, color: gCol, anchor: .leading)
            if d.stallWarning {
                text(&c, "STALL", CGPoint(x: r.midX, y: r.minY + 14), size: 13, weight: .heavy, color: Deck.red)
            } else if d.overspeed {
                text(&c, "OVERSPEED", CGPoint(x: r.midX, y: r.minY + 14), size: 13, weight: .heavy, color: Deck.red)
            }
        }
    }

    // MARK: tapes

    private func speedTape(_ c: inout GraphicsContext) {
        let r = CGRect(x: 0, y: 0, width: tapeW, height: size.height)
        c.fill(Path(r), with: .color(Color(hex: 0x0B0E10)))
        guard let d else { return }
        let mid = r.midY, ppk = r.height / 90
        let ias = max(0, d.ias)
        var t = c; t.clip(to: Path(r))
        // speed bands on the right edge (only when the aircraft gives them)
        func band(_ lo: Double, _ hi: Double, _ col: Color) {
            guard hi > lo else { return }
            let y0 = mid - (hi - ias) * ppk, y1 = mid - (lo - ias) * ppk
            t.fill(Path(CGRect(x: r.maxX - 5, y: y0, width: 5, height: y1 - y0)), with: .color(col))
        }
        if d.vs1 > 0 && d.vc > d.vs1 { band(d.vs1, d.vc, Deck.green) }
        if d.vc > 0 && d.vne > d.vc { band(d.vc, d.vne, Deck.amber) }
        if d.vne > 0 { band(d.vne, d.vne + 300, Deck.red) }
        let lo = Int((ias - 50) / 10) * 10, hi = Int((ias + 50) / 10) * 10
        for k in stride(from: max(0, lo), through: hi, by: 10) {
            let y = mid - (Double(k) - ias) * ppk
            var p = Path(); p.move(to: CGPoint(x: r.maxX - 12, y: y)); p.addLine(to: CGPoint(x: r.maxX - 5, y: y))
            t.stroke(p, with: .color(.white.opacity(0.85)), lineWidth: 1)
            if k % 20 == 0 { DeckTexts.draw(&t, String(k), size: 11 * s, weight: .medium, color: .white.opacity(0.85),
                                            at: CGPoint(x: r.maxX - 16, y: y), anchor: .trailing) }
        }
        let warn = d.overspeed || d.stallWarning
        pointerBox(&c, rect: CGRect(x: 3, y: mid - 14 * s, width: r.width - 8, height: 28 * s), pointRight: true,
                   text: String(format: "%.0f", ias), color: warn ? Deck.red : Deck.white)
        let kt = CGRect(x: 2, y: 2, width: r.width - 4, height: 20 * s)
        c.fill(Path(roundedRect: kt, cornerRadius: 3), with: .color(.black))
        text(&c, "KT", CGPoint(x: kt.midX, y: kt.midY), size: 9.5, color: Deck.label)
        if d.tas > 0 {
            let b = CGRect(x: 2, y: r.maxY - 22 * s, width: r.width - 4, height: 20 * s)
            c.fill(Path(roundedRect: b, cornerRadius: 3), with: .color(.black))
            text(&c, String(format: "TAS %.0f", d.tas), CGPoint(x: b.midX, y: b.midY), size: 9.5, color: Deck.label)
        }
    }

    private func altTape(_ c: inout GraphicsContext) {
        let r = CGRect(x: size.width - tapeW - 4, y: 0, width: tapeW, height: size.height)
        c.fill(Path(r), with: .color(Color(hex: 0x0B0E10)))
        guard let d else { return }
        let mid = r.midY, ppf = r.height / 900
        let alt = d.altFt
        var t = c; t.clip(to: Path(r))
        let lo = Int((alt - 500) / 100) * 100, hi = Int((alt + 500) / 100) * 100
        for k in stride(from: lo, through: hi, by: 100) {
            let y = mid - (Double(k) - alt) * ppf
            var p = Path(); p.move(to: CGPoint(x: r.minX, y: y)); p.addLine(to: CGPoint(x: r.minX + (k % 500 == 0 ? 10 : 6), y: y))
            t.stroke(p, with: .color(.white.opacity(0.85)), lineWidth: 1)
            if k % 200 == 0 { DeckTexts.draw(&t, String(k), size: 10.5 * s, weight: .medium, color: .white.opacity(0.85),
                                             at: CGPoint(x: r.minX + 13, y: y), anchor: .leading) }
        }
        // the selected altitude: a cyan notch on the tape, and its number on top
        if d.apAltitudeSet > 0 {
            let y = min(max(mid - (d.apAltitudeSet - alt) * ppf, r.minY + 4), r.maxY - 4)
            t.fill(Path(CGRect(x: r.minX, y: y - 5, width: 5, height: 10)), with: .color(Deck.cyan))
            let top = CGRect(x: r.minX + 2, y: 2, width: r.width - 4, height: 20 * s)
            c.fill(Path(roundedRect: top, cornerRadius: 3), with: .color(.black))
            text(&c, String(format: "%.0f", d.apAltitudeSet), CGPoint(x: top.midX, y: top.midY), size: 11.5, color: Deck.cyan)
        }
        pointerBox(&c, rect: CGRect(x: r.minX + 4, y: mid - 14 * s, width: r.width - 6, height: 28 * s), pointRight: false,
                   text: String(format: "%.0f", (alt / 10).rounded() * 10), color: Deck.white)
        let ft = CGRect(x: r.minX + 2, y: r.maxY - 22 * s, width: r.width - 4, height: 20 * s)
        c.fill(Path(roundedRect: ft, cornerRadius: 3), with: .color(.black))
        text(&c, "FT", CGPoint(x: ft.midX, y: ft.midY), size: 9.5, color: Deck.label)
    }

    /// Vertical speed: a number under the altitude box, green climbing, white level.
    private func vsi(_ c: inout GraphicsContext) {
        guard let d else { return }
        let r = CGRect(x: size.width - tapeW - 4, y: 0, width: tapeW, height: size.height)
        let v = (d.vs / 50).rounded() * 50
        guard abs(v) >= 50 else { return }
        let y = r.midY + 30
        text(&c, String(format: "%.0f", abs(v)), CGPoint(x: r.midX + 5, y: y), size: 10.5, color: Deck.white)
        // a small triangle for the direction
        let ax = r.midX - 18
        var tri = Path()
        if v > 0 {
            tri.move(to: CGPoint(x: ax, y: y - 5)); tri.addLine(to: CGPoint(x: ax - 4.5, y: y + 3.5)); tri.addLine(to: CGPoint(x: ax + 4.5, y: y + 3.5))
        } else {
            tri.move(to: CGPoint(x: ax, y: y + 5)); tri.addLine(to: CGPoint(x: ax - 4.5, y: y - 3.5)); tri.addLine(to: CGPoint(x: ax + 4.5, y: y - 3.5))
        }
        tri.closeSubpath()
        c.fill(tri, with: .color(Deck.white))
    }

    private func pointerBox(_ c: inout GraphicsContext, rect: CGRect, pointRight: Bool, text s: String, color: Color) {
        var p = Path()
        let tip: CGFloat = 7
        if pointRight {
            p.addRoundedRect(in: CGRect(x: rect.minX, y: rect.minY, width: rect.width - tip, height: rect.height), cornerSize: CGSize(width: 3, height: 3))
            p.move(to: CGPoint(x: rect.maxX - tip, y: rect.midY - 6)); p.addLine(to: CGPoint(x: rect.maxX, y: rect.midY))
            p.addLine(to: CGPoint(x: rect.maxX - tip, y: rect.midY + 6))
        } else {
            p.addRoundedRect(in: CGRect(x: rect.minX + tip, y: rect.minY, width: rect.width - tip, height: rect.height), cornerSize: CGSize(width: 3, height: 3))
            p.move(to: CGPoint(x: rect.minX + tip, y: rect.midY - 6)); p.addLine(to: CGPoint(x: rect.minX, y: rect.midY))
            p.addLine(to: CGPoint(x: rect.minX + tip, y: rect.midY + 6))
        }
        c.fill(p, with: .color(.black))
        c.stroke(p, with: .color(.white.opacity(0.85)), lineWidth: 1.2)
        let cx = pointRight ? rect.minX + (rect.width - tip) / 2 : rect.minX + tip + (rect.width - tip) / 2
        text(&c, s, CGPoint(x: cx, y: rect.midY), size: 15, weight: .bold, color: color)
    }
}
