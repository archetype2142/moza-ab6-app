import SwiftUI

/// The bay: dark graphite under a desk lamp; flat card strips; amber for anything live, vermilion only for
/// conflict and Stop.
enum Theme {
    static let ground = Color(hex: 0x141719)
    static let rail = Color(hex: 0x1D2124)
    static let well = Color(hex: 0x0F1213)
    static let plate = Color(hex: 0x1B1F21)
    static let rule = Color(hex: 0x2C3235)
    static let ruleSoft = Color(hex: 0x23282B)

    static let ink = Color(hex: 0xF3EFE4)
    static let ink2 = Color(hex: 0xB9B6AC)
    static let ink3 = Color(hex: 0x80877F)
    static let ink4 = Color(hex: 0x5C635E)

    static let live = Color(hex: 0xF2B33D)
    static let stop = Color(hex: 0xC8402C)
    static let conflict = Color(hex: 0xE0533C)
    static let ok = Color(hex: 0x86C77F)

    /// Strip colours, one per kind of action.
    static let stripKey = Color(hex: 0xE9DCB8)
    static let stripMouse = Color(hex: 0xBCD3E4)
    static let stripMacro = Color(hex: 0xEFC0AD)
    static let stripPC = Color(hex: 0xC6DCC0)
    static let stripSim = Color(hex: 0xD3C6E6)
    static let stripInk = Color(hex: 0x1F2325)

    static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }
}

extension Color {
    init(hex: UInt32, alpha: Double = 1) {
        self.init(.sRGB, red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255,
                  blue: Double(hex & 0xFF) / 255, opacity: alpha)
    }
}

/// Small grey section label, the same everywhere.
struct SectionLabel: View {
    let text: String
    var body: some View {
        Text(text)
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(Theme.ink3)
    }
}

func percent(_ v: Double, signed: Bool = true) -> String {
    var p = v * 100
    if abs(p) < 0.05 { p = 0 }
    if !signed { return String(format: "%.0f%%", p) }
    let s = p == 0 ? "0.0%" : String(format: "%+.1f%%", p)
    return s.replacingOccurrences(of: "-", with: "−")
}
