// Short sim checklists per aircraft profile (AircraftProfile ids). Trim's own simplified lists for flying in MSFS,
// not the manufacturers' checklists.

import Foundation

struct ChecklistItem: Hashable {
    let item: String
    let action: String
}

struct ChecklistSection: Identifiable, Hashable {
    let title: String
    let items: [ChecklistItem]
    var id: String { title }
}

enum Checklists {
    private static func s(_ title: String, _ pairs: [(String, String)]) -> ChecklistSection {
        ChecklistSection(title: title, items: pairs.map { ChecklistItem(item: $0.0, action: $0.1) })
    }

    static func forAircraft(_ id: String) -> [ChecklistSection] {
        switch id {
        case "c172", "da40": return pistonSingle(stick: id == "da40")
        case "pc12": return turboprop(twin: false)
        case "c408": return turboprop(twin: true)
        case "sf50": return visionJet
        case "fa18": return hornet
        default: return generic
        }
    }

    static func pistonSingle(stick: Bool) -> [ChecklistSection] {
        [
            s("Before start", [
                ("Parking brake", "Set"), ("Fuel selector", "Both"), ("Circuit breakers", "In"),
                ("Avionics", "Off"), ("Battery", "On"), ("Fuel quantity", "Check"), ("Beacon", "On"),
            ]),
            s("Engine start", [
                ("Mixture", "Rich"), ("Throttle", "Open ¼ inch"), ("Fuel pump", stick ? "On" : "On for priming, then off"),
                ("Propeller area", "Clear"), ("Magnetos", "Start, release to Both"),
                ("Oil pressure", "Rising in 30 s"), ("Alternator", "On"), ("Avionics", "On"),
            ]),
            s("Before takeoff", [
                ("Parking brake", "Set"), ("Flight controls", "Free and correct"), ("Trim", "Takeoff"),
                ("Run-up", "1800 RPM: mags, carb heat, gauges"), ("Altimeter", "Set"), ("Flaps", "0–10°"),
                ("Lights", "Landing, strobes on"), ("Transponder", "Alt"),
            ]),
            s("Cruise", [
                ("Power", "Set"), ("Mixture", "Lean for altitude"), ("Fuel", "Check balance"), ("Trim", "Set"),
            ]),
            s("Before landing", [
                ("Fuel selector", "Both"), ("Mixture", "Rich"), ("Fuel pump", stick ? "On" : "As required"),
                ("Landing light", "On"), ("Flaps", "As required"), ("Speed", stick ? "70 kt final" : "65 kt final"),
            ]),
            s("Shutdown", [
                ("Parking brake", "Set"), ("Avionics", "Off"), ("Mixture", "Idle cut-off"),
                ("Magnetos", "Off"), ("Alternator and battery", "Off"),
            ]),
        ]
    }

    static func turboprop(twin: Bool) -> [ChecklistSection] {
        let engines = twin ? "Both engines" : "Engine"
        return [
            s("Before start", [
                ("Parking brake", "Set"), ("Battery", "On"), ("Fuel quantity", "Check"), ("Fuel pumps", "On"),
                ("Beacon", "On"), ("Condition lever", "Cut-off"), ("Power lever", "Idle"),
            ]),
            s("Engine start", [
                ("Starter", "Engage"), ("Ng above 13%", "Condition to ground idle"), ("ITT", "Watch, stay in limits"),
                ("Ng at idle", "Starter off"), ("Generator", "On"), ("Avionics", "On"), (engines, "Gauges in the green"),
            ]),
            s("Before takeoff", [
                ("Flight controls", "Free and correct"), ("Trim", "Takeoff"), ("Flaps", "Takeoff"),
                ("Condition", "Flight idle / max"), ("Altimeter", "Set"), ("Transponder", "Alt"),
                ("Lights", "Landing, strobes on"),
            ]),
            s("Climb and cruise", [
                ("Torque and ITT", "Within limits"), ("Pressurisation", twin ? "N/A" : "Check"),
                ("Ice protection", "As required"), ("Fuel balance", "Check"),
            ]),
            s("Before landing", [
                ("Altimeter", "Set"), ("Gear", twin ? "Fixed" : "Down, three green"), ("Flaps", "As required"),
                ("Condition", "Max"), ("Landing light", "On"),
            ]),
            s("Shutdown", [
                ("Parking brake", "Set"), ("Power", "Idle, 1 min"), ("Avionics", "Off"),
                ("Condition", "Cut-off"), ("Generator and battery", "Off"),
            ]),
        ]
    }

    static let visionJet: [ChecklistSection] = [
        s("Before start", [
            ("Parking brake", "Set"), ("Battery", "On"), ("Fuel quantity and balance", "Check"),
            ("Beacon", "On"), ("Throttle", "Idle"),
        ]),
        s("Engine start", [
            ("Engine", "Start"), ("N1, N2, ITT", "Rising, in limits"), ("Generator", "On"),
            ("Avionics", "On"), ("Flight plan", "Loaded"),
        ]),
        s("Before takeoff", [
            ("Trim", "Takeoff"), ("Flaps", "Takeoff"), ("Altimeter", "Set"), ("Ice protection", "As required"),
            ("Lights", "Landing, strobes on"), ("Autopilot", "Set up"),
        ]),
        s("Before landing", [
            ("Gear", "Down, three green"), ("Flaps", "Landing"), ("Speed", "Vref"), ("Landing light", "On"),
        ]),
        s("Shutdown", [("Parking brake", "Set"), ("Throttle", "Off"), ("Avionics and battery", "Off")]),
    ]

    static let hornet: [ChecklistSection] = [
        s("Before start", [
            ("Parking brake", "Set"), ("Battery", "On"), ("Canopy", "Closed"), ("Fuel", "Check"),
        ]),
        s("Engine start", [
            ("APU", "On, ready"), ("Right engine crank", "Right, throttle to idle at 25%"),
            ("Left engine crank", "Left, throttle to idle at 25%"), ("APU", "Off"), ("Generators", "On"),
        ]),
        s("Before takeoff", [
            ("Flaps", "Half"), ("Trim", "Takeoff"), ("Launch bar", "Up"), ("Altimeter", "Set"),
            ("Lights", "As required"), ("Weapons", "Safe"),
        ]),
        s("Before landing", [
            ("Gear", "Down"), ("Flaps", "Full"), ("Hook", "As required"), ("AoA", "On speed, 8.1°"),
        ]),
        s("Shutdown", [("Parking brake", "Set"), ("Throttles", "Off"), ("Battery", "Off")]),
    ]

    static let generic: [ChecklistSection] = [
        s("Before start", [("Parking brake", "Set"), ("Battery", "On"), ("Fuel", "Check"), ("Beacon", "On")]),
        s("Engine start", [("Engines", "Start"), ("Gauges", "Green"), ("Avionics", "On")]),
        s("Before takeoff", [
            ("Flight controls", "Free and correct"), ("Trim", "Takeoff"), ("Flaps", "Takeoff"),
            ("Altimeter", "Set"), ("Lights", "On"),
        ]),
        s("Before landing", [("Gear", "Down"), ("Flaps", "Landing"), ("Landing light", "On")]),
        s("Shutdown", [("Parking brake", "Set"), ("Engines", "Off"), ("Battery", "Off")]),
    ]
}
