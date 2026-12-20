import AppKit
import SwiftUI

/// The flight deck's glass-cockpit language: black glass on a dark bezel, white numbers, cyan for what the pilot
/// set, green for active autopilot modes, magenta for the route, amber and red for cautions and warnings.
enum Deck {
    static let bezel = Color(hex: 0x0E1113)
    static let glass = Color(hex: 0x040506)
    static let plate = Color(hex: 0x1B1F22)
    static let plateHover = Color(hex: 0x252A2E)
    static let rule = Color(hex: 0x262C30)
    static let white = Color(hex: 0xF2F4F5)
    static let label = Color(hex: 0x8D979E)
    static let dim = Color(hex: 0x4E575D)
    static let cyan = Color(hex: 0x3BDDEC)
    static let green = Color(hex: 0x41E27A)
    static let magenta = Color(hex: 0xEE44D8)
    static let amber = Color(hex: 0xFFB524)
    static let red = Color(hex: 0xFF4D40)
    static let symbol = Color(hex: 0xFFD426)
    static let sky = Color(hex: 0x2F68B5)
    static let earth = Color(hex: 0x74491F)

    static func num(_ size: CGFloat, _ weight: Font.Weight = .semibold) -> Font {
        .system(size: size, weight: weight).monospacedDigit()
    }
}

/// How big the deck draws: 1 on a 1400×860 window, more on a big second screen.
private struct DeckScaleKey: EnvironmentKey { static let defaultValue: CGFloat = 1 }
extension EnvironmentValues {
    var deckScale: CGFloat {
        get { self[DeckScaleKey.self] }
        set { self[DeckScaleKey.self] = newValue }
    }
}

private struct DeckFont: ViewModifier {
    let size: CGFloat, weight: Font.Weight, numeric: Bool
    @Environment(\.deckScale) private var s
    func body(content: Content) -> some View {
        content.font(numeric ? Deck.num(size * s, weight) : .system(size: size * s, weight: weight))
    }
}

extension View {
    /// Numbers: tabular digits, scaled with the deck.
    func deckNum(_ size: CGFloat, _ weight: Font.Weight = .semibold) -> some View {
        modifier(DeckFont(size: size, weight: weight, numeric: true))
    }
    /// Labels and words, scaled with the deck.
    func deckSys(_ size: CGFloat, _ weight: Font.Weight = .regular) -> some View {
        modifier(DeckFont(size: size, weight: weight, numeric: false))
    }
}

/// What the deck says about the link, the stick and the force, in one line along the mode bar.
struct DeckStatus {
    var live = false
    /// Data is coming, but MSFS is in its menus or paused.
    var paused = false
    var text = ""
    var perSecond = 0
    /// "MSFS" or "DCS": which sim is talking.
    var sim = "MSFS"
    var stick = ""
    var stickOn = false
    var force = ""
    var forceOn = false
    var note: String?
}

/// Small grey data label in caps: avionics' own way of naming a value.
struct DeckLabel: View {
    let text: String
    var color: Color = Deck.label
    var body: some View {
        Text(text.uppercased())
            .deckSys(10, .bold)
            .tracking(0.7)
            .foregroundStyle(color)
    }
}

/// One display: black glass with a hairline edge.
struct DeckGlass<Content: View>: View {
    var padding: CGFloat = 12
    @ViewBuilder let content: Content
    @Environment(\.deckScale) private var sc
    var body: some View {
        content
            .padding(padding * sc)
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Deck.glass))
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Deck.rule))
    }
}

/// A hardware-style key: a small lamp above the label that lights green while the mode is on.
struct DeckKey: View {
    let title: String
    var on: Bool? = nil
    var lampColor: Color = Deck.green
    var height: CGFloat = 44
    var size: CGFloat = 12.5
    let action: () -> Void
    @State private var hover = false
    @Environment(\.deckScale) private var sc

    var body: some View {
        Button(action: action) {
            VStack(spacing: 5 * sc) {
                if on != nil {
                    Capsule().fill(on == true ? lampColor : Deck.dim.opacity(0.5))
                        .frame(width: 16 * sc, height: 3 * sc)
                        .shadow(color: on == true ? lampColor.opacity(0.6) : .clear, radius: 3, y: 0.5)
                }
                Text(title)
                    .font(.system(size: size, weight: .bold))
                    .tracking(0.4)
                    .foregroundStyle(on == true ? lampColor : Deck.white)
                    .lineLimit(1).minimumScaleFactor(0.7)
            }
            .frame(maxWidth: .infinity, minHeight: height * sc)
            .contentShape(Rectangle())
        }
        .buttonStyle(DeckKeyStyle(hover: hover))
        .onHover { hover = $0 }
        .accessibilityAddTraits(on == true ? .isSelected : [])
    }
}

struct DeckKeyStyle: ButtonStyle {
    var hover: Bool
    @Environment(\.isEnabled) private var enabled
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(configuration.isPressed ? Deck.rule : hover && enabled ? Deck.plateHover : Deck.plate)
                    .shadow(color: .black.opacity(configuration.isPressed ? 0 : 0.5), radius: 1.5, y: 1.5)
            )
            .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous).strokeBorder(Color.white.opacity(0.06)))
            .offset(y: configuration.isPressed ? 1 : 0)
            .opacity(enabled ? 1 : 0.4)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// A small square icon key (swap, step, range).
struct DeckIconKey: View {
    let icon: String
    var help: String
    var width: CGFloat = 26
    var height: CGFloat = 24
    let action: () -> Void
    @State private var hover = false
    @Environment(\.deckScale) private var sc
    var body: some View {
        Button(action: action) {
            Image(systemName: icon)
                .deckSys(11, .bold)
                .foregroundStyle(Deck.white)
                .frame(width: width * sc, height: height * sc)
                .contentShape(Rectangle())
        }
        .buttonStyle(DeckKeyStyle(hover: hover))
        .onHover { hover = $0 }
        .help(help)
        .accessibilityLabel(help)
    }
}

/// A knob, glass-cockpit style: the set value in cyan. Scroll over it to turn it (Shift for big steps), or click
/// the chevrons.
struct DeckKnob: View {
    let label: String
    let value: String?
    var unit: String = ""
    var extra: (title: String, action: () -> Void)? = nil
    let turn: (_ detents: Int, _ big: Bool) -> Void
    @State private var hover = false
    @Environment(\.deckScale) private var sc

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                DeckLabel(text: label)
                Spacer(minLength: 4)
                if let extra {
                    Button(extra.title, action: extra.action)
                        .buttonStyle(.plain)
                        .deckSys(9.5, .bold).tracking(0.5)
                        .foregroundStyle(Deck.label)
                        .padding(.horizontal, 5).padding(.vertical, 1.5)
                        .overlay(Capsule().strokeBorder(Deck.rule))
                        .help("Set it to where the aircraft is now")
                }
            }
            HStack(spacing: 6) {
                DeckIconKey(icon: "chevron.left", help: "\(label) down", width: 22, height: 26) { turn(-1, false) }
                HStack(alignment: .firstTextBaseline, spacing: 2) {
                    Text(value ?? "–").deckNum(19).foregroundStyle(value == nil ? Deck.dim : Deck.cyan)
                        .contentTransition(.numericText())
                    Text(unit).deckSys(10, .bold).foregroundStyle(Deck.cyan.opacity(0.75))
                }
                .lineLimit(1).minimumScaleFactor(0.6)
                .frame(maxWidth: .infinity)
                DeckIconKey(icon: "chevron.right", help: "\(label) up", width: 22, height: 26) { turn(1, false) }
            }
        }
        .padding(.horizontal, 10 * sc).padding(.vertical, 8 * sc)
        .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(hover ? Color.white.opacity(0.035) : .clear))
        .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(hover ? Deck.cyan.opacity(0.35) : Deck.rule))
        .onHover { h in
            hover = h
            DeckScroll.shared.target = h ? turn : nil
        }
        .help("Scroll to turn, Shift for bigger steps")
        .accessibilityElement(children: .combine)
        .accessibilityLabel(label)
        .accessibilityValue(value ?? "no value")
        .accessibilityAdjustableAction { dir in turn(dir == .increment ? 1 : -1, false) }
    }
}

/// One scroll-wheel monitor for every knob: the knob under the pointer takes the wheel.
@MainActor
final class DeckScroll {
    static let shared = DeckScroll()
    var target: ((Int, Bool) -> Void)? {
        didSet { if target != nil { install() } }
    }
    private var monitor: Any?
    private var acc = 0.0

    private func install() {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] e in
            MainActor.assumeIsolated {
                guard let self, let t = self.target else { return e }
                var dy = e.scrollingDeltaY
                if e.isDirectionInvertedFromDevice { dy = -dy }
                let big = e.modifierFlags.contains(.shift)
                if e.hasPreciseScrollingDeltas {
                    self.acc += dy
                    let steps = Int(self.acc / 14)
                    if steps != 0 { self.acc -= Double(steps) * 14; t(steps, big) }
                    if e.phase == .ended || e.momentumPhase == .ended { self.acc = 0 }
                } else if dy != 0 {
                    let n = max(1, Int(abs(dy).rounded()))
                    t(dy > 0 ? n : -n, big)
                }
                return nil
            }
        }
    }
}

/// A row in an instrument block: label, then the value on the right.
struct DeckRow: View {
    let label: String
    let value: String?
    var unit: String = ""
    var color: Color = Deck.white
    @Environment(\.deckScale) private var sc
    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            DeckLabel(text: label)
            Spacer(minLength: 6)
            Text(value ?? "–").deckNum(15).foregroundStyle(value == nil ? Deck.dim : color)
            if !unit.isEmpty {
                Text(unit).deckSys(9.5, .bold).foregroundStyle(Deck.label)
                    .frame(width: 26 * sc, alignment: .leading)
            }
        }
    }
}

/// A horizontal gauge, engine-display style: a track, a filled band up to the value, a pointer.
struct DeckBar: View {
    let fraction: Double?
    var color: Color = Deck.white
    var body: some View {
        GeometryReader { g in
            let f = min(1, max(0, fraction ?? 0))
            ZStack(alignment: .leading) {
                Capsule().fill(Deck.rule).frame(height: 4)
                if fraction != nil {
                    Capsule().fill(color.opacity(0.85)).frame(width: max(4, g.size.width * f), height: 4)
                    Triangle().fill(color).frame(width: 9, height: 7)
                        .offset(x: g.size.width * f - 4.5, y: -7)
                }
            }
            .frame(maxHeight: .infinity)
        }
        .frame(height: 14)
    }
}

struct Triangle: Shape {
    func path(in r: CGRect) -> Path {
        var p = Path()
        p.move(to: CGPoint(x: r.minX, y: r.minY))
        p.addLine(to: CGPoint(x: r.maxX, y: r.minY))
        p.addLine(to: CGPoint(x: r.midX, y: r.maxY))
        p.closeSubpath()
        return p
    }
}

func deckTime(_ seconds: Double?) -> String? {
    guard let s = seconds, s.isFinite, s >= 0, s < 360_000 else { return nil }
    let m = Int(s / 60)
    return m >= 60 ? String(format: "%d:%02d", m / 60, m % 60) : String(format: "%d:%02d", m, Int(s) % 60)
}

func deckFreq(_ mhz: Double?, digits: Int) -> String? {
    guard let f = mhz, f > 1 else { return nil }
    return String(format: "%.\(digits)f", f)
}

/// Laying text out is most of what the instruments cost each frame. The same few hundred strings come back again
/// and again (ladder numbers, compass points, tape labels), so each is laid out once and drawn from here after.
enum DeckTexts {
    // only ever touched from the main thread, where every Canvas draws
    nonisolated(unsafe) private static var cache: [String: GraphicsContext.ResolvedText] = [:]

    static func draw(_ c: inout GraphicsContext, _ s: String, size: CGFloat, weight: Font.Weight = .semibold,
                     color: Color = Deck.white, at p: CGPoint, anchor: UnitPoint = .center) {
        let key = "\(s)\u{1}\(Int(size * 10))\u{1}\(weight)\u{1}\(color)"
        let r: GraphicsContext.ResolvedText
        if let hit = cache[key] {
            r = hit
        } else {
            if cache.count > 800 { cache.removeAll(keepingCapacity: true) }
            r = c.resolve(Text(verbatim: s).font(Deck.num(size, weight)).foregroundStyle(color))
            cache[key] = r
        }
        c.draw(r, at: p, anchor: anchor)
    }
}
