// The physical controls of the MHG grip and the AB6 base, where they sit, and which HID button each one
// turns out to be. MOZA doesn't publish the button numbers, so Trim learns them: the teach pass lights
// each control on the drawing and records the button that goes down.
//
// Layout from MOZA's AB6 manual (p. 4) and product photos: LAUNCH top-left of the head, the POV mini
// stick centre, DATA (5-way) top-right, TGT (5-way) lower-left, REV lower-right, TGL (lit) and CTL
// (rocks forward and back, and presses in, per the owner's grip) on the head's right side, DEF (5-way) on the left wing, a two-stage trigger and a pinky
// button on the front, 8 keys on the base (1–4 left, 5–8 right) and 2 sliders.

import CoreGraphics
import Foundation

enum Face { case front, side, base }

enum ControlShape { case button, mushroom, hat5, hat5Cross, lever3, trigger, ministick, baseKey, slider }

struct PhysicalControl: Identifiable {
    let id: String          // "data"
    let legend: String      // what's printed on it, or a short name
    let name: String        // MOZA's name
    let face: Face
    let center: CGPoint     // in the face's design space
    let shape: ControlShape
    let inputs: [String]    // sub-inputs, e.g. ["up","right","down","left","push"]
}

/// One learnable input: "data.up".
struct PhysicalInput: Hashable {
    let control: String
    let part: String
    var key: String { part.isEmpty ? control : "\(control).\(part)" }
}

enum StickLayout {
    /// Design spaces: front 200×320, side 130×320, base 360×170.
    static let controls: [PhysicalControl] = [
        PhysicalControl(id: "trigger", legend: "Trigger", name: "Dual-stage trigger", face: .side, center: CGPoint(x: 96, y: 150), shape: .trigger, inputs: ["1", "2"]),
        PhysicalControl(id: "launch", legend: "LAUNCH", name: "Launch button", face: .front, center: CGPoint(x: 58, y: 74), shape: .mushroom, inputs: [""]),
        PhysicalControl(id: "data", legend: "DATA", name: "Sensor management switch", face: .front, center: CGPoint(x: 142, y: 74), shape: .hat5Cross, inputs: ["up", "right", "down", "left", "push"]),
        PhysicalControl(id: "tgt", legend: "TGT", name: "Target management switch", face: .front, center: CGPoint(x: 62, y: 116), shape: .hat5, inputs: ["up", "right", "down", "left", "push"]),
        PhysicalControl(id: "rev", legend: "REV", name: "Mode cycle button", face: .front, center: CGPoint(x: 138, y: 116), shape: .button, inputs: [""]),
        PhysicalControl(id: "pov", legend: "POV", name: "Mini stick", face: .front, center: CGPoint(x: 100, y: 88), shape: .ministick, inputs: ["push", "up", "right", "down", "left"]),
        PhysicalControl(id: "def", legend: "DEF", name: "Countermeasure management switch", face: .front, center: CGPoint(x: 38, y: 166), shape: .hat5, inputs: ["up", "right", "down", "left", "push"]),
        PhysicalControl(id: "tgl", legend: "TGL", name: "Warning button (lit)", face: .side, center: CGPoint(x: 34, y: 62), shape: .button, inputs: [""]),
        PhysicalControl(id: "ctl", legend: "CTL", name: "Navigation management switch", face: .side, center: CGPoint(x: 72, y: 58), shape: .hat5, inputs: ["forward", "back", "push"]),
        PhysicalControl(id: "nws", legend: "Pinky", name: "Nosewheel steering lock button", face: .side, center: CGPoint(x: 92, y: 232), shape: .button, inputs: [""]),
    ] + (1...8).map { n in
        let left = n <= 4
        let row = CGFloat((n - 1) % 4)
        return PhysicalControl(id: "base\(n)", legend: "\(n)", name: "Base button \(n)", face: .base,
                               center: CGPoint(x: left ? 56 : 304, y: 30 + row * 30), shape: .baseKey, inputs: [""])
    }

    /// The order the teach pass walks through.
    static let teachOrder: [PhysicalInput] = controls.flatMap { c in c.inputs.map { PhysicalInput(control: c.id, part: $0) } }

    static func control(_ id: String) -> PhysicalControl? { controls.first { $0.id == id } }

    /// The four directions of a switch, clockwise from the top as drawn ("" where it doesn't go that way).
    /// CTL is drawn from the right side, where forward is to the right and back is toward you.
    static func directions(_ c: PhysicalControl) -> [String] {
        c.face == .side ? ["", "forward", "", "back"] : ["up", "right", "down", "left"]
    }

    /// "DATA up", "Trigger, first stage", "Base button 3".
    static func label(_ i: PhysicalInput) -> String {
        guard let c = control(i.control) else { return i.key }
        switch (c.shape, i.part) {
        case (.trigger, "1"): return "Trigger, first stage"
        case (.trigger, "2"): return "Trigger, all the way"
        case (.ministick, "push"): return "POV stick, pressed in"
        case (.ministick, let p): return "POV \(p)"
        case (_, ""): return c.shape == .baseKey ? c.name : "\(c.legend) button"
        default: return "\(c.legend) \(i.part)"
        }
    }

    /// What to tell the pilot during the teach pass.
    static func instruction(_ i: PhysicalInput) -> String {
        guard let c = control(i.control) else { return "Press it" }
        switch (c.shape, i.part) {
        case (.trigger, "1"): return "Pull the trigger to the first click and hold it"
        case (.trigger, "2"): return "Now pull it all the way"
        case (.ministick, "push"): return "Press the POV mini stick straight down"
        case (.ministick, let p): return "Push the POV mini stick \(p)"
        case (.hat5, "push"), (.hat5Cross, "push"): return "Press \(c.legend) straight in"
        case (.hat5, let p), (.hat5Cross, let p): return "Push \(c.legend) \(p)"
        case (.baseKey, _): return "Press button \(c.legend) on the base"
        default: return "Press \(c.legend)"
        }
    }
}
