// The EFB's numbers from the PC: fuel tanks, payload stations, weights and weather, once a second in a top-level
// "efb" object next to "sim". The Mac sets tank quantities and payload weights with "SET:<key>" events (value in
// hundredths), and syncs the altimeter with BAROMETRIC.

import Foundation
import Observation

struct EFBTank: Identifiable, Equatable {
    let key: String          // tank_lm
    let name: String         // Left main
    var gallons: Double
    var capacity: Double
    var id: String { key }
}

struct EFBStation: Identifiable, Equatable {
    let index: Int           // 1-based, PAYLOAD STATION WEIGHT:n
    var name: String
    var pounds: Double
    var id: Int { index }
}

struct EFBWeather: Equatable {
    var oatC: Double?
    var pressureInHg: Double?
    var qnhMb: Double?
    var visibilityM: Double?
    var inCloud = false
    var precip = 0           // mask: 2 none, 4 rain, 8 snow
    var baroSetInHg: Double?
    var indicatedAltFt: Double?
    var pressureAltFt: Double?

    /// Density altitude from pressure altitude and OAT (the standard rule of thumb: 120 ft per °C off ISA).
    var densityAltFt: Double? {
        guard let pa = pressureAltFt, let t = oatC else { return nil }
        let isa = 15 - 1.98 * pa / 1000
        return pa + 120 * (t - isa)
    }
    var qnhInHg: Double? { qnhMb.map { $0 / 33.8639 } }
}

struct EFBNearby: Identifiable, Equatable {
    let id: String
    let lat: Double, lon: Double
    let elevFt: Double
    let distNm: Double
    let bearing: Double      // true
}

struct EFBRunwayEnd: Equatable {
    let ident: String        // 04, 22L
    let headingTrue: Double
}

struct EFBRunway: Identifiable, Equatable {
    let ends: [EFBRunwayEnd]
    let lengthFt: Double, widthFt: Double
    let surface: String
    var id: String { ends.map(\.ident).joined(separator: "/") }
    var name: String { id }
}

struct EFBFrequency: Identifiable, Equatable {
    let kind: String
    let mhz: Double
    let name: String
    var id: String { "\(kind)\(mhz)\(name)" }
}

struct EFBAirport: Equatable {
    let icao: String
    let name: String
    let lat: Double, lon: Double
    let elevFt: Double
    let runways: [EFBRunway]
    let frequencies: [EFBFrequency]
}

/// What kind of aircraft this is, as the sim describes it (Trim picks pages and the force profile from it).
struct EFBAircraftFacts: Equatable {
    var engines = 0
    var engineType: Int?     // 0 piston, 1 jet, 2 none, 3 helo turbine, 4 rocket, 5 turboprop
    var retractable = false
    var tailDragger = false
    var spoilers = false
    var autopilot = false
    var flapPositions = 0
    var vClimb: Double?, vRotate: Double?, vTakeoff: Double?, cruiseAltFt: Double?

    var kind: String {
        switch engineType {
        case 1: return engines > 1 ? "Twin jet" : "Jet"
        case 5: return engines > 1 ? "Twin turboprop" : "Turboprop"
        case 0: return engines > 1 ? "Piston twin" : "Piston single"
        case 3: return "Helicopter"
        case 2: return "Glider"
        default: return "Aircraft"
        }
    }
}

@MainActor @Observable
final class EFBState {
    static let shared = EFBState()

    private(set) var tanks: [EFBTank] = []
    private(set) var stations: [EFBStation] = []
    private(set) var totalLb: Double?
    private(set) var emptyLb: Double?
    private(set) var maxGrossLb: Double?
    private(set) var fuelLb: Double?
    private(set) var cgPercent: Double?
    private(set) var weather = EFBWeather()
    private(set) var updatedAt = 0.0
    private(set) var facts = EFBAircraftFacts()
    private(set) var nearest: [EFBNearby] = []
    private(set) var nearestAt = 0.0
    private(set) var airports: [String: EFBAirport] = [:]
    /// ICAOs asked for and when (an answer comes within a second or two, or not at all for unknown codes).
    private(set) var asked: [String: Double] = [:]

    /// Sends an event to the PC (StickLink.event); set by the model.
    @ObservationIgnored var send: ((String, Int) -> Void)?
    /// Values the user just set, shown until the sim reports them (or 4 s pass).
    @ObservationIgnored private var pending: [String: (value: Double, until: Double)] = [:]

    var fresh: Bool { Date.timeIntervalSinceReferenceDate - updatedAt < 3 }
    var fuelGallons: Double { tanks.reduce(0) { $0 + $1.gallons } }
    var fuelCapacity: Double { tanks.reduce(0) { $0 + $1.capacity } }
    var payloadLb: Double { stations.reduce(0) { $0 + $1.pounds } }

    // MARK: - from the PC

    private nonisolated(unsafe) static var inbox: [String: Any]?
    private nonisolated(unsafe) static var nearInbox: [[String: Any]]?
    private nonisolated(unsafe) static var aptInbox: [[String: Any]] = []
    private nonisolated static let lock = NSLock()
    private nonisolated(unsafe) static var hopQueued = false

    /// Call with every packet, from any thread (SimLink's receive thread): keeps only the newest "efb" object.
    nonisolated static func receive(_ packet: [String: Any]) {
        let e = packet["efb"] as? [String: Any]
        let near = packet["near"] as? [[String: Any]]
        let apt = packet["apt"] as? [String: Any]
        guard e != nil || near != nil || apt != nil else { return }
        lock.lock()
        if let e { inbox = e }
        if let near { nearInbox = near }
        if let apt, aptInbox.count < 16 { aptInbox.append(apt) }
        let hop = !hopQueued
        hopQueued = true
        lock.unlock()
        guard hop else { return }
        DispatchQueue.main.async {
            lock.lock()
            let e = inbox, near = nearInbox, apts = aptInbox
            inbox = nil; nearInbox = nil; aptInbox = []
            hopQueued = false
            lock.unlock()
            MainActor.assumeIsolated {
                if let e { shared.ingest(e) }
                if let near { shared.ingestNearest(near) }
                for a in apts { shared.ingestAirport(a) }
            }
        }
    }

    private static let tankNames: [(String, String)] = [
        ("c", "Center"), ("c2", "Center 2"), ("c3", "Center 3"),
        ("lm", "Left main"), ("la", "Left aux"), ("lt", "Left tip"),
        ("rm", "Right main"), ("ra", "Right aux"), ("rt", "Right tip"),
        ("x1", "External 1"), ("x2", "External 2"),
    ]

    func ingest(_ e: [String: Any]) {
        func n(_ k: String) -> Double? { (e[k] as? NSNumber)?.doubleValue }
        let now = Date.timeIntervalSinceReferenceDate
        pending = pending.filter { $0.value.until > now }
        func shown(_ key: String, _ v: Double) -> Double {
            if let p = pending[key] {
                if abs(p.value - v) < 0.6 { pending[key] = nil } else { return p.value }
            }
            return v
        }

        var t: [EFBTank] = []
        for (k, name) in Self.tankNames {
            guard let cap = n("tankcap_\(k)"), cap > 0.05 else { continue }
            let key = "tank_\(k)"
            t.append(EFBTank(key: key, name: name, gallons: shown(key, n(key) ?? 0), capacity: cap))
        }
        if t != tanks { tanks = t }

        let names = (e["pl_names"] as? [String]) ?? []
        let count = min(12, Int(n("pl_n") ?? 0))
        var s: [EFBStation] = []
        if count > 0 {
            for i in 1...count {
                let key = "pl_w\(i)"
                let name = i - 1 < names.count && !names[i - 1].isEmpty ? names[i - 1] : "Station \(i)"
                s.append(EFBStation(index: i, name: name, pounds: shown(key, n(key) ?? 0)))
            }
        }
        if s != stations { stations = s }

        totalLb = n("w_total"); emptyLb = n("w_empty"); maxGrossLb = n("w_max"); fuelLb = n("w_fuel")
        cgPercent = n("cg")
        var w = EFBWeather()
        w.oatC = n("oat"); w.pressureInHg = n("p_inhg"); w.qnhMb = n("qnh_mb"); w.visibilityM = n("vis_m")
        w.inCloud = (n("in_cloud") ?? 0) > 0.5; w.precip = Int(n("precip") ?? 0)
        w.baroSetInHg = n("baro_set"); w.indicatedAltFt = n("ind_alt"); w.pressureAltFt = n("pres_alt")
        if w != weather { weather = w }
        var f = EFBAircraftFacts()
        f.engines = Int(n("engines") ?? 0); f.engineType = n("engine_type").map { Int($0) }
        f.retractable = (n("retractable") ?? 0) > 0.5; f.tailDragger = (n("tail_dragger") ?? 0) > 0.5
        f.spoilers = (n("spoiler_avail") ?? 0) > 0.5; f.autopilot = (n("ap_avail") ?? 0) > 0.5
        f.flapPositions = Int(n("flap_positions") ?? 0)
        f.vClimb = n("v_climb").flatMap { $0 > 1 ? $0 : nil }; f.vRotate = n("v_rot").flatMap { $0 > 1 ? $0 : nil }
        f.vTakeoff = n("v_to").flatMap { $0 > 1 ? $0 : nil }; f.cruiseAltFt = n("cruise_alt").flatMap { $0 > 1 ? $0 : nil }
        if f != facts { facts = f }
        updatedAt = now
    }

    func ingestNearest(_ list: [[String: Any]]) {
        func n(_ o: [String: Any], _ k: String) -> Double { (o[k] as? NSNumber)?.doubleValue ?? 0 }
        nearest = list.compactMap { o in
            guard let id = o["id"] as? String, !id.isEmpty else { return nil }
            return EFBNearby(id: id, lat: n(o, "lat"), lon: n(o, "lon"), elevFt: n(o, "elev"),
                             distNm: n(o, "dist"), bearing: n(o, "brg"))
        }
        nearestAt = Date.timeIntervalSinceReferenceDate
    }

    private static let designators = ["", "L", "R", "C", "W", "A", "B"]
    private static let compass = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"]
    /// Surface codes as MSFS numbers them (the common ones; anything else shows its code).
    private static let surfaces: [Int: String] = [
        0: "Concrete", 1: "Grass", 2: "Water", 3: "Grass (bumpy)", 4: "Asphalt", 5: "Short grass", 6: "Long grass",
        7: "Hard turf", 8: "Snow", 9: "Ice", 10: "Urban", 11: "Forest", 12: "Dirt", 13: "Coral", 14: "Gravel",
        15: "Oil treated", 16: "Steel mats", 17: "Bituminous", 18: "Brick", 19: "Macadam", 20: "Planks",
        21: "Sand", 22: "Shale", 23: "Tarmac",
    ]
    private static let frequencyKinds = [
        "", "ATIS", "Multicom", "Unicom", "CTAF", "Ground", "Tower", "Clearance", "Approach", "Departure",
        "Center", "FSS", "AWOS", "ASOS", "Clearance (pre-taxi)", "Remote clearance",
    ]

    private static func runwayIdent(_ number: Int, _ designator: Int) -> String {
        let n: String
        switch number {
        case 1...36: n = String(format: "%02d", number)
        case 37...44: n = compass[number - 37]
        default: n = number == 0 ? "" : "\(number)"
        }
        return n + (designator >= 0 && designator < designators.count ? designators[designator] : "")
    }

    func ingestAirport(_ o: [String: Any]) {
        func n(_ o: [String: Any], _ k: String) -> Double { (o[k] as? NSNumber)?.doubleValue ?? 0 }
        func i(_ o: [String: Any], _ k: String) -> Int { (o[k] as? NSNumber)?.intValue ?? 0 }
        guard let icao = o["icao"] as? String else { return }
        let runways: [EFBRunway] = ((o["runways"] as? [[String: Any]]) ?? []).map { r in
            let h = n(r, "hdg")
            var ends = [EFBRunwayEnd(ident: Self.runwayIdent(i(r, "p_num"), i(r, "p_des")), headingTrue: h)]
            if i(r, "s_num") > 0 {
                ends.append(EFBRunwayEnd(ident: Self.runwayIdent(i(r, "s_num"), i(r, "s_des")),
                                         headingTrue: (h + 180).truncatingRemainder(dividingBy: 360)))
            }
            let code = i(r, "surface")
            return EFBRunway(ends: ends, lengthFt: n(r, "len_ft"), widthFt: n(r, "wid_ft"),
                             surface: Self.surfaces[code] ?? "Surface \(code)")
        }
        let freqs: [EFBFrequency] = ((o["freqs"] as? [[String: Any]]) ?? []).map { f in
            let k = i(f, "type")
            return EFBFrequency(kind: k > 0 && k < Self.frequencyKinds.count ? Self.frequencyKinds[k] : "Frequency",
                                mhz: n(f, "hz") / 1_000_000, name: (f["name"] as? String) ?? "")
        }
        .filter { $0.mhz > 100 && $0.mhz < 140 }
        airports[icao] = EFBAirport(icao: icao, name: (o["name"] as? String) ?? icao, lat: n(o, "lat"), lon: n(o, "lon"),
                                    elevFt: n(o, "elev"), runways: runways, frequencies: freqs)
    }

    /// Asks the PC for an airport's runways and frequencies (once a minute at most per airport).
    func requestAirport(_ icao: String) {
        let code = icao.uppercased().filter { $0.isLetter || $0.isNumber }
        guard !code.isEmpty, code.count <= 8 else { return }
        let now = Date.timeIntervalSinceReferenceDate
        if let t = asked[code], now - t < 60 { return }
        asked[code] = now
        send?("AIRPORT:\(code)", 0)
    }

    // MARK: - to the PC

    func setTank(_ key: String, gallons: Double) {
        guard let i = tanks.firstIndex(where: { $0.key == key }) else { return }
        let v = max(0, min(tanks[i].capacity, gallons))
        tanks[i].gallons = v
        pending[key] = (v, Date.timeIntervalSinceReferenceDate + 4)
        send?("SET:\(key)", Int((v * 100).rounded()))
    }

    /// Every tank to the same share of its capacity (0…1).
    func fillAll(_ share: Double) {
        for t in tanks { setTank(t.key, gallons: t.capacity * share) }
    }

    func setStation(_ index: Int, pounds: Double) {
        guard let i = stations.firstIndex(where: { $0.index == index }) else { return }
        let v = max(0, min(5000, pounds))
        stations[i].pounds = v
        let key = "pl_w\(index)"
        pending[key] = (v, Date.timeIntervalSinceReferenceDate + 4)
        send?("SET:\(key)", Int((v * 100).rounded()))
    }

    func syncAltimeter() { send?("BAROMETRIC", 0) }
}
