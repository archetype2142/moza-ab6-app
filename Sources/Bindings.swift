// What each stick button does, per profile, as the Buttons page shows it. trim-core decides when a binding
// fires; CoreBridge's MacHost posts the keyboard and mouse events to macOS (needs Accessibility permission).

import AppKit
import CoreGraphics
import Foundation

/// A key with modifiers, as recorded from the keyboard.
struct KeyCombo: Codable, Hashable {
    var keyCode: UInt16
    var modifiers: UInt64   // CGEventFlags raw value, modifier bits only
    var label: String       // the key's own name, e.g. "G", "F7", "Space"

    var display: String {
        let f = CGEventFlags(rawValue: modifiers)
        var s = ""
        if f.contains(.maskControl) { s += "⌃" }
        if f.contains(.maskAlternate) { s += "⌥" }
        if f.contains(.maskShift) { s += "⇧" }
        if f.contains(.maskCommand) { s += "⌘" }
        return s + label
    }
}

enum MouseAction: String, Codable, CaseIterable {
    case left, right, middle, scrollUp, scrollDown
    var title: String {
        switch self {
        case .left: "Left click"
        case .right: "Right click"
        case .middle: "Middle click"
        case .scrollUp: "Scroll up"
        case .scrollDown: "Scroll down"
        }
    }
}

struct MacroStep: Codable, Hashable, Identifiable {
    var id = UUID()
    var key: KeyCombo
    /// How long the key is held, then the pause before the next step, in milliseconds.
    var holdMS: Int = 40
    var gapMS: Int = 80
}

enum ButtonAction: Codable, Hashable {
    /// Nothing from Trim: games that read the stick directly see the button.
    case joystick
    case key(KeyCombo)
    case mouse(MouseAction)
    case macro([MacroStep])
    /// A sim event (MSFS, through PC Viewer), sent on each press: the autopilot panel, gear, flaps, lights.
    case sim(String, Int)

    var kind: ActionKind {
        switch self {
        case .joystick: .joystick
        case .key: .key
        case .mouse: .mouse
        case .macro: .macro
        case .sim: .sim
        }
    }

    var summary: String {
        switch self {
        case .joystick: "Joystick button"
        case .key(let k): k.display
        case .mouse(let m): m.title
        case .macro(let steps):
            steps.isEmpty ? "Empty macro" : steps.map(\.key.display).joined(separator: " · ")
        case .sim(let e, let v): v == 0 ? e : "\(e) \(v)"
        }
    }
}

enum ActionKind: String, CaseIterable, Identifiable {
    case joystick, key, mouse, macro, sim
    var id: String { rawValue }
    var title: String {
        switch self {
        case .joystick: "Joystick"
        case .key: "Key"
        case .mouse: "Mouse"
        case .macro: "Macro"
        case .sim: "Sim"
        }
    }
}

/// Hat directions are bindable like buttons; they use ids from 200.
enum Control {
    static let hatBase = 200
    static func name(_ id: Int) -> String {
        id >= hatBase ? "Hat \(hatWords(id - hatBase).lowercased())" : "Button \(id + 1)"
    }
    static func code(_ id: Int) -> String {
        id >= hatBase ? ["H↑", "H↗", "H→", "H↘", "H↓", "H↙", "H←", "H↖"][id - hatBase] : "B\(id + 1)"
    }
}

struct Profile: Codable, Identifiable, Hashable {
    var id = UUID().uuidString
    var name: String
    /// Apps this profile follows. Empty = the "Everywhere" profile.
    var apps: [String] = []
    var appNames: [String] = []
    var bindings: [Int: ButtonAction] = [:]
}

/// macOS's Accessibility permission, which posting key and mouse events needs.
enum BindingEngine {
    static var hasPermission: Bool { AXIsProcessTrusted() }

    static func askPermission() {
        let opts = ["AXTrustedCheckOptionPrompt": true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
    }
}

/// Names for the keys a recorder sees, by macOS virtual key code.
enum KeyNames {
    static let special: [UInt16: String] = [
        36: "Return", 48: "Tab", 49: "Space", 51: "Delete", 53: "Esc", 117: "⌦", 115: "Home", 119: "End",
        116: "Page Up", 121: "Page Down", 123: "←", 124: "→", 125: "↓", 126: "↑", 76: "Enter",
        122: "F1", 120: "F2", 99: "F3", 118: "F4", 96: "F5", 97: "F6", 98: "F7", 100: "F8", 101: "F9",
        109: "F10", 103: "F11", 111: "F12", 105: "F13", 107: "F14", 113: "F15",
        82: "Num 0", 83: "Num 1", 84: "Num 2", 85: "Num 3", 86: "Num 4", 87: "Num 5", 88: "Num 6", 89: "Num 7",
        91: "Num 8", 92: "Num 9", 65: "Num .", 67: "Num *", 69: "Num +", 78: "Num −", 75: "Num /",
    ]

    static func combo(from e: NSEvent) -> KeyCombo {
        let label = special[e.keyCode] ?? (e.charactersIgnoringModifiers ?? "?").uppercased()
        var f: CGEventFlags = []
        if e.modifierFlags.contains(.control) { f.insert(.maskControl) }
        if e.modifierFlags.contains(.option) { f.insert(.maskAlternate) }
        if e.modifierFlags.contains(.shift) { f.insert(.maskShift) }
        if e.modifierFlags.contains(.command) { f.insert(.maskCommand) }
        return KeyCombo(keyCode: e.keyCode, modifiers: f.rawValue, label: label)
    }
}
