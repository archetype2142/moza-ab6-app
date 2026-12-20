// What each stick button does, per profile, and the engine that does it: keyboard and mouse events
// posted to macOS (needs Accessibility permission), from the HID thread so a press costs no UI time.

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

    var kind: ActionKind {
        switch self {
        case .joystick: .joystick
        case .key: .key
        case .mouse: .mouse
        case .macro: .macro
        }
    }

    var summary: String {
        switch self {
        case .joystick: "Joystick button"
        case .key(let k): k.display
        case .mouse(let m): m.title
        case .macro(let steps):
            steps.isEmpty ? "Empty macro" : steps.map(\.key.display).joined(separator: " · ")
        }
    }
}

enum ActionKind: String, CaseIterable, Identifiable {
    case joystick, key, mouse, macro
    var id: String { rawValue }
    var title: String {
        switch self {
        case .joystick: "Joystick"
        case .key: "Key"
        case .mouse: "Mouse"
        case .macro: "Macro"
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
    var id = UUID()
    var name: String
    /// Apps this profile follows. Empty = the "Everywhere" profile.
    var apps: [String] = []
    var appNames: [String] = []
    var bindings: [Int: ButtonAction] = [:]
}

/// Runs on the HID thread. Holds its own copy of the active bindings so it never waits on the main thread.
final class BindingEngine: @unchecked Sendable {
    private let lock = NSLock()
    private var bindings: [Int: ButtonAction] = [:]
    private var previous = StickState()
    private let macroQueue = DispatchQueue(label: "Trim macros", qos: .userInteractive)
    private let source = CGEventSource(stateID: .hidSystemState)
    var enabled = true

    func use(_ b: [Int: ButtonAction]) { lock.withLock { bindings = b } }

    static var hasPermission: Bool { AXIsProcessTrusted() }

    static func askPermission() {
        let opts = ["AXTrustedCheckOptionPrompt": true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
    }

    /// Called with every new stick state.
    func handle(_ s: StickState) {
        let (b, on) = lock.withLock { (bindings, enabled) }
        defer { previous = s }
        guard on, !b.isEmpty else { return }
        for id in b.keys {
            let was = pressed(previous, id), now = pressed(s, id)
            if was != now, let a = b[id] { fire(a, down: now) }
        }
    }

    private func pressed(_ s: StickState, _ id: Int) -> Bool {
        id >= Control.hatBase ? s.hat == id - Control.hatBase : s.isPressed(id)
    }

    private func fire(_ a: ButtonAction, down: Bool) {
        switch a {
        case .joystick:
            return
        case .key(let k):
            post(k, down: down)   // held for as long as the button is
        case .mouse(let m):
            mouse(m, down: down)
        case .macro(let steps):
            guard down else { return }
            macroQueue.async { [self] in
                for st in steps {
                    post(st.key, down: true)
                    usleep(useconds_t(max(10, st.holdMS)) * 1000)
                    post(st.key, down: false)
                    usleep(useconds_t(max(0, st.gapMS)) * 1000)
                }
            }
        }
    }

    private func post(_ k: KeyCombo, down: Bool) {
        guard let e = CGEvent(keyboardEventSource: source, virtualKey: k.keyCode, keyDown: down) else { return }
        e.flags = CGEventFlags(rawValue: k.modifiers)
        e.post(tap: .cghidEventTap)
    }

    private func mouse(_ m: MouseAction, down: Bool) {
        let loc = CGEvent(source: nil)?.location ?? .zero
        switch m {
        case .scrollUp, .scrollDown:
            guard down else { return }
            CGEvent(scrollWheelEvent2Source: source, units: .line, wheelCount: 1, wheel1: m == .scrollUp ? 3 : -3, wheel2: 0, wheel3: 0)?
                .post(tap: .cghidEventTap)
        case .left, .right, .middle:
            let (type, button): (CGEventType, CGMouseButton) = switch m {
            case .left: (down ? .leftMouseDown : .leftMouseUp, .left)
            case .right: (down ? .rightMouseDown : .rightMouseUp, .right)
            default: (down ? .otherMouseDown : .otherMouseUp, .center)
            }
            CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: loc, mouseButton: button)?
                .post(tap: .cghidEventTap)
        }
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
