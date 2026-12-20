// Force profiles per aircraft: the stick feels like the aeroplane MSFS is flying. Trim picks one from the
// aircraft's name in the sim; turning a knob tunes that aircraft's profile and Trim remembers it.

import Foundation

struct AircraftProfile: Identifiable, Equatable {
    let id: String
    let name: String
    let detail: String
    let match: [String]         // lowercase bits of MSFS's aircraft title
    let feel: SimFeel

    static let other = AircraftProfile(id: "other", name: "Other aircraft",
        detail: "Your own settings for anything without a profile.", match: [], feel: SimFeel())

    static let all: [AircraftProfile] = [
        AircraftProfile(id: "fa18", name: "F/A-18 Super Hornet",
            detail: "Fly-by-wire fighter: firm centre, about 1/7 of the force per G up to 7.5 G, light on speed, "
                + "only goes light when the sim calls a stall.",
            match: ["f/a-18", "fa-18", "fa18", "f-18", "hornet"],
            feel: make { f in
                f.centring = 0.6; f.gWeight = 0.8; f.gRange = 6.5; f.speedWeight = 0.25; f.rollShare = 0.5
                f.turbulence = 0.6; f.buffet = 0.7; f.ground = 0.7; f.engine = 0.5; f.systems = 0.7
                f.stallOnWarning = true
            }),
        // DCS World modules (matched on DCS's unit type, e.g. "F-16C_50", "A-10C_2"). When DCS's own force
        // feedback is relayed these only shape Trim's extra effects; without it they're the whole feel.
        AircraftProfile(id: "f16", name: "F-16C Viper",
            detail: "Fly-by-wire side stick: very firm centre that barely gives, heavy per G up to 9 G, "
                + "light with speed.",
            match: ["f-16", "f16"],
            feel: make { f in
                f.centring = 0.75; f.gWeight = 0.9; f.gRange = 8; f.speedWeight = 0.2; f.rollShare = 0.6
                f.turbulence = 0.5; f.buffet = 0.6; f.ground = 0.6; f.engine = 0.45; f.systems = 0.6
                f.stallOnWarning = true
            }),
        AircraftProfile(id: "a10", name: "A-10C Warthog",
            detail: "Hydraulic, conventional stick: solid centre, stiffens with speed, a big buffet before the "
                + "stall, two fans humming behind you.",
            match: ["a-10", "a10"],
            feel: make { f in
                f.centring = 0.5; f.gWeight = 0.7; f.gRange = 5; f.speedWeight = 0.6; f.rollShare = 0.5
                f.turbulence = 0.7; f.buffet = 0.85; f.ground = 0.8; f.engine = 0.45; f.systems = 0.7
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "f14", name: "F-14 Tomcat",
            detail: "Heavy mechanical stick: firm, loads up with G and speed, wing rock and buffet at high AoA.",
            match: ["f-14", "f14"],
            feel: make { f in
                f.centring = 0.55; f.gWeight = 0.85; f.gRange = 6.5; f.speedWeight = 0.65; f.rollShare = 0.5
                f.turbulence = 0.6; f.buffet = 0.9; f.ground = 0.75; f.engine = 0.5; f.systems = 0.7
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "warbird", name: "Warbird (P-51, Spitfire, Bf 109, Fw 190…)",
            detail: "Cable-driven fighter: light centre, very heavy at speed, a strong stall buffet, the big "
                + "piston engine pounding through the stick.",
            match: ["p-51", "tf-51", "spitfire", "bf-109", "fw-190", "p-47", "mosquito", "i-16"],
            feel: make { f in
                f.centring = 0.3; f.gWeight = 0.7; f.gRange = 5; f.speedWeight = 0.9; f.rollShare = 0.5
                f.turbulence = 0.8; f.buffet = 0.9; f.ground = 0.9; f.engine = 0.8; f.systems = 0.5
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "helo", name: "Helicopter (UH-1H, Mi-8, Ka-50, AH-64…)",
            detail: "Cyclic on a light force-trim spring: almost no centring, little change with speed, the "
                + "rotor's beat through everything.",
            match: ["uh-1", "mi-8", "mi-24", "ka-50", "ah-64", "sa342", "oh-58", "ch-47"],
            feel: make { f in
                f.centring = 0.15; f.gWeight = 0.2; f.gRange = 3; f.speedWeight = 0.15; f.rollShare = 0.9
                f.turbulence = 0.9; f.buffet = 0.6; f.ground = 0.6; f.engine = 0.8; f.systems = 0.6
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "c172", name: "Cessna 172 Skyhawk",
            detail: "Light and cable-driven: soft centre, stiffens a lot with airspeed, a clear stall buffet, "
                + "the engine's beat and a bumpy fixed-gear roll.",
            match: ["172", "skyhawk"],
            feel: make { f in
                f.centring = 0.35; f.gWeight = 0.6; f.gRange = 2.8; f.speedWeight = 0.7; f.rollShare = 0.4
                f.turbulence = 0.8; f.buffet = 0.8; f.ground = 0.8; f.engine = 0.6; f.systems = 0.4
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "sf50", name: "Cirrus Vision Jet G2",
            detail: "Personal jet: medium weight, firm at speed, smooth turbine, gear that rumbles and clunks.",
            match: ["vision", "sf50"],
            feel: make { f in
                f.centring = 0.45; f.gWeight = 0.6; f.gRange = 2.5; f.speedWeight = 0.55; f.rollShare = 0.45
                f.turbulence = 0.6; f.buffet = 0.6; f.ground = 0.6; f.engine = 0.15; f.systems = 0.6
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "c408", name: "Cessna 408 SkyCourier",
            detail: "Big twin turboprop: heavy yoke, heavy ailerons, loads up quickly with G and speed.",
            match: ["408", "skycourier", "sky courier"],
            feel: make { f in
                f.centring = 0.6; f.gWeight = 0.7; f.gRange = 2.0; f.speedWeight = 0.8; f.rollShare = 0.6
                f.turbulence = 0.6; f.buffet = 0.7; f.ground = 0.7; f.engine = 0.35; f.systems = 0.5
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "pc12", name: "Pilatus PC-12",
            detail: "Big single turboprop: solid yoke that firms up with speed and G, a strong shudder at the "
                + "stall warning (its stick shaker), the turbine's hum, gear that rumbles and clunks.",
            match: ["pc-12", "pc12", "pc 12", "pilatus"],
            feel: make { f in
                f.centring = 0.5; f.gWeight = 0.7; f.gRange = 2.4; f.speedWeight = 0.7; f.rollShare = 0.55
                f.turbulence = 0.65; f.buffet = 0.85; f.ground = 0.6; f.engine = 0.3; f.systems = 0.6
                f.stallOnWarning = false
            }),
        AircraftProfile(id: "da40", name: "Diamond DA40",
            detail: "Stick-flown and crisp: light centre, light roll, a clear stall buffet, the engine's beat.",
            match: ["da40", "da 40", "da-40"],
            feel: make { f in
                f.centring = 0.3; f.gWeight = 0.5; f.gRange = 2.8; f.speedWeight = 0.6; f.rollShare = 0.35
                f.turbulence = 0.75; f.buffet = 0.7; f.ground = 0.7; f.engine = 0.5; f.systems = 0.4
                f.stallOnWarning = false
            }),
    ]

    static var choices: [AircraftProfile] { all + [other] }

    static func find(_ id: String) -> AircraftProfile { choices.first { $0.id == id } ?? other }

    /// The profile for an MSFS aircraft title, if one matches.
    static func matching(_ title: String) -> AircraftProfile? {
        let t = title.lowercased()
        guard !t.isEmpty else { return nil }
        return all.first { p in p.match.contains { t.contains($0) } }
    }

    private static func make(_ edit: (inout SimFeel) -> Void) -> SimFeel {
        var f = SimFeel(); edit(&f); return f
    }
}

extension AppModel {
    private static let tunedKey = "trim.aircraftFeel"
    private static let currentKey = "trim.aircraft"

    /// Each aircraft's feel as the user last tuned it (missing: the built-in profile).
    private var tunedFeels: [String: SimFeel] {
        get {
            guard let d = UserDefaults.standard.data(forKey: Self.tunedKey),
                  let v = try? JSONDecoder().decode([String: SimFeel].self, from: d) else { return [:] }
            return v
        }
        set { if let d = try? JSONEncoder().encode(newValue) { UserDefaults.standard.set(d, forKey: Self.tunedKey) } }
    }

    /// Restores the last aircraft at launch. The user's earlier single setting becomes "Other aircraft".
    func loadAircraft() {
        AircraftSwitch.loaded = true
        if tunedFeels["other"] == nil { tunedFeels["other"] = simFeel }
        let id = UserDefaults.standard.string(forKey: Self.currentKey) ?? AircraftProfile.other.id
        switchAircraft(to: id)
    }

    /// Called with MSFS's aircraft title whenever it changes. A profile picked by hand stays until the
    /// sim loads a different aircraft.
    func aircraftTitleChanged(_ title: String) {
        guard !title.isEmpty else { return }
        aircraftPicked = false
        switchAircraft(to: (AircraftProfile.matching(title) ?? .other).id)
    }

    /// Picked from the MSFS page.
    func pickAircraft(_ id: String) {
        aircraftPicked = true
        switchAircraft(to: id)
    }

    /// Puts an aircraft's profile back to Trim's built-in values.
    func resetAircraftFeel() {
        let p = AircraftProfile.find(aircraft)
        var t = tunedFeels; t[p.id] = nil; tunedFeels = t
        switching = true; simFeel = p.feel; switching = false
    }

    func switchAircraft(to id: String) {
        guard id != aircraft || simFeel != (tunedFeels[id] ?? AircraftProfile.find(id).feel) else { return }
        aircraft = id
        UserDefaults.standard.set(id, forKey: Self.currentKey)
        switching = true
        simFeel = tunedFeels[id] ?? AircraftProfile.find(id).feel
        switching = false
    }

    /// From simFeel's didSet: a knob turned by hand tunes the current aircraft's profile.
    func aircraftFeelEdited() {
        guard AircraftSwitch.loaded, !switching else { return }
        var t = tunedFeels; t[aircraft] = simFeel; tunedFeels = t
    }

    var aircraftTuned: Bool { tunedFeels[aircraft] != nil && tunedFeels[aircraft] != AircraftProfile.find(aircraft).feel }

    private var switching: Bool {
        get { AircraftSwitch.on }
        set { AircraftSwitch.on = newValue }
    }
}

@MainActor private enum AircraftSwitch { static var on = false; static var loaded = false }
