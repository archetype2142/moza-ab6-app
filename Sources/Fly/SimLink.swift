import Foundation
import Darwin

/// One packet of live flight data from Microsoft Flight Simulator on the PC. The PC's agent reads SimConnect
/// (remote-desk host/src/sim_win.rs) and sends it on the stream's data channel; PC Viewer passes it on to
/// 127.0.0.1:47615 (viewer/src/stream.rs). Values are the sim's own, in its own conventions: pitch is negative
/// nose up and bank positive left wing down in MSFS (FlightSim.follow flips them for the HUD).
struct SimData: Equatable {
    var ias = 0.0, g = 1.0, aoa = 0.0, stallAoa = 0.0
    var stallWarning = false, overspeed = false
    var pitch = 0.0, bank = 0.0, heading = 0.0, vs = 0.0
    /// Body accelerations, ft/s²: x lateral, y vertical, z along the nose.
    var ax = 0.0, ay = 0.0, az = 0.0
    var onGround = false, gearDown = false, gearPct = 0.0, flaps = 0.0
    var rpm = 0.0, n1 = 0.0, throttle = 0.0
    var autopilot = false
    var trimElevator = 0.0, trimAileron = 0.0
    /// Where the sim thinks the pilot's stick is (−1…1): it moves only if MSFS sees a stick.
    var yokeX = 0.0, yokeY = 0.0
    /// Design speeds, knots (0 when the aircraft doesn't say).
    var vs0 = 0.0, vs1 = 0.0, vc = 0.0, vne = 0.0
    var altFt = 0.0, aglFt = 0.0, groundKt = 0.0, tas = 0.0
    /// The control surfaces (−1…1): where the autopilot has them when it flies.
    var elevator = 0.0, aileron = 0.0
    // autopilot panel
    var apHeading = false, apAltitude = false, apVS = false, apNav = false, apApproach = false, apFLC = false, apYawDamper = false
    var apHeadingBug = 0.0, apAltitudeSet = 0.0, apVSSet = 0.0, apSpeedSet = 0.0
    var parkingBrake = false
    var lightNav = false, lightBeacon = false, lightStrobe = false, lightLanding = false, lightTaxi = false
    var flapIndex = 0, flapPositions = 0
    var fuelGal = 0.0, windKt = 0.0, windFrom = 0.0
    // flight deck: position, route, radios, engine (nil until the PC's agent sends them)
    var lat: Double?, lon: Double?, hdgTrue: Double?, track: Double?, magvar: Double?
    var gpsPlan = false
    var wpNext = "", wpPrev = ""
    var wpNextLat: Double?, wpNextLon: Double?, wpPrevLat: Double?, wpPrevLon: Double?
    var wpDist: Double?, wpBrg: Double?, wpETE: Double?, destETE: Double?, xtk: Double?
    var com1: Double?, com1Stby: Double?, nav1: Double?, nav1Stby: Double?, xpdr: Int?
    var fuelFlow: Double?, oilT: Double?, oilP: Double?, fuelCap: Double?
    var title = "", atcID = ""
    /// Which sim sent it: "msfs" (the default) or "dcs" (docs/dcs-contract.md §1).
    var source = "msfs"
    var isDCS: Bool { source == "dcs" }
    /// One entry per engine when the aircraft has more than one; the plain rpm/n1/… above are engine 1.
    var engines: [SimEngine] = []
    /// The loaded flight plan, departure to arrival (kept by SimLink between the packets that carry it).
    var route: [SimRoutePoint]?
    var routeVersion: Int?
    var plan: SimPlan?
    /// The electric fuel pump as the 2024 C172 reports it (the plain fuel-pump simvar doesn't move there).
    var fsPump1: Bool?
    /// MSFS's menus, or paused: the numbers in the packet mean nothing then.
    var menu = false
    // the cockpit's switches (nil until the PC sends them)
    var battery: Bool?, alternator: Bool?, avionics: Bool?, fuelPump: Bool?
    var magLeft: Bool?, magRight: Bool?, starter: Bool?, mixture: Double?, pitotHeat: Bool?
    var running: Bool?, gearRetractable: Bool?, engineType: Int?, busVolts: Double?
    /// What the stick is on the PC: "vjoy 1", "xbox", "none", or "" (nothing sent yet).
    var joy = ""
    /// In flight (true) or in the menus (false); nil until the PC has said.
    var flying: Bool?

    init() {}

    init(_ d: [String: Any]) {
        func n(_ k: String) -> Double { (d[k] as? NSNumber)?.doubleValue ?? 0 }
        func b(_ k: String) -> Bool { n(k) > 0.5 }
        ias = n("ias"); g = d["g"] == nil ? 1 : n("g"); aoa = n("aoa"); stallAoa = n("stall_aoa")
        stallWarning = b("stall"); overspeed = b("over")
        pitch = n("pitch"); bank = n("bank"); heading = n("hdg"); vs = n("vs")
        ax = n("ax"); ay = n("ay"); az = n("az")
        onGround = b("gnd"); gearDown = b("gear"); gearPct = n("gear_pct"); flaps = n("flaps")
        rpm = n("rpm"); n1 = n("n1"); throttle = n("thr")
        autopilot = b("ap")
        trimElevator = n("trim_e"); trimAileron = n("trim_a")
        yokeX = n("yoke_x"); yokeY = n("yoke_y")
        vs0 = n("vs0"); vs1 = n("vs1"); vc = n("vc"); vne = n("vne")
        altFt = n("alt"); aglFt = n("agl"); groundKt = n("gs"); tas = n("tas")
        elevator = n("elev"); aileron = n("ail")
        apHeading = b("ap_hdg"); apAltitude = b("ap_alt"); apVS = b("ap_vs"); apNav = b("ap_nav")
        apApproach = b("ap_apr"); apFLC = b("ap_flc"); apYawDamper = b("ap_yd")
        apHeadingBug = n("ap_hdg_v"); apAltitudeSet = n("ap_alt_v"); apVSSet = n("ap_vs_v"); apSpeedSet = n("ap_spd_v")
        parkingBrake = b("pbrake")
        lightNav = b("l_nav"); lightBeacon = b("l_bcn"); lightStrobe = b("l_strb"); lightLanding = b("l_land"); lightTaxi = b("l_taxi")
        flapIndex = Int(n("flap_idx")); flapPositions = Int(n("flap_n"))
        fuelGal = n("fuel"); windKt = n("wind"); windFrom = n("wind_dir")
        func o(_ k: String) -> Double? { (d[k] as? NSNumber)?.doubleValue }
        func str(_ k: String) -> String { (d[k] as? String)?.trimmingCharacters(in: .whitespaces) ?? "" }
        lat = o("lat"); lon = o("lon"); hdgTrue = o("hdg_t"); track = o("trk"); magvar = o("magvar")
        gpsPlan = b("gps_fp")
        wpNext = str("wp_next"); wpPrev = str("wp_prev")
        wpNextLat = o("wp_next_lat"); wpNextLon = o("wp_next_lon"); wpPrevLat = o("wp_prev_lat"); wpPrevLon = o("wp_prev_lon")
        wpDist = o("wp_dist"); wpBrg = o("wp_brg"); wpETE = o("wp_ete"); destETE = o("dest_ete"); xtk = o("xtk")
        com1 = o("com1"); com1Stby = o("com1_sb"); nav1 = o("nav1"); nav1Stby = o("nav1_sb"); xpdr = o("xpdr").map { Int($0) }
        fuelFlow = o("ff"); oilT = o("oil_t"); oilP = o("oil_p"); fuelCap = o("fuel_cap")
        title = str("title"); atcID = str("atc_id")
        if let list = d["eng"] as? [[String: Any]] {
            let n = (d["n_eng"] as? NSNumber)?.intValue ?? list.count
            engines = list.prefix(max(0, min(n, 4))).map { e in
                func v(_ k: String) -> Double? { (e[k] as? NSNumber)?.doubleValue }
                return SimEngine(rpm: v("rpm"), n1: v("n1"), throttle: v("thr"), fuelFlow: v("ff"), oilT: v("oil_t"), oilP: v("oil_p"))
            }
        }
        if let r = d["route"] as? [[String: Any]] {
            route = r.compactMap { w in
                guard let la = (w["lat"] as? NSNumber)?.doubleValue, let lo = (w["lon"] as? NSNumber)?.doubleValue else { return nil }
                return SimRoutePoint(id: (w["id"] as? String) ?? "", lat: la, lon: lo, altFt: (w["alt"] as? NSNumber)?.doubleValue,
                                     kind: (w["kind"] as? String) ?? "")
            }
        }
        routeVersion = (d["route_v"] as? NSNumber)?.intValue
        if let p = d["plan"] as? [String: Any] {
            func t(_ k: String) -> String { (p[k] as? String) ?? "" }
            plan = SimPlan(title: t("title"), type: t("type"), dep: t("dep"), dest: t("dest"),
                           depName: t("dep_name"), destName: t("dest_name"), cruiseFt: (p["cruise"] as? NSNumber)?.doubleValue)
        }
        fsPump1 = o("fs_pump1").map { $0 > 0.5 }
        func ob(_ k: String) -> Bool? { o(k).map { $0 > 0.5 } }
        battery = ob("bat"); alternator = ob("alt_sw"); avionics = ob("avionics"); fuelPump = ob("fuel_pump")
        magLeft = ob("mag_l"); magRight = ob("mag_r"); starter = ob("starter"); mixture = o("mixture"); pitotHeat = ob("pitot")
        running = ob("running"); gearRetractable = ob("gear_retract"); engineType = o("eng_type").map { Int($0) }; busVolts = o("volts")
        menu = b("menu") || d["flying"] as? Bool == false
            || (ax == 0 && ay == 0 && az == 0 && abs(g) < 0.3 && d["ax"] != nil)
        joy = d["joy"] as? String ?? ""
        flying = (d["flying"] as? NSNumber)?.boolValue
    }
}

struct SimEngine: Equatable {
    var rpm: Double?, n1: Double?, throttle: Double?, fuelFlow: Double?, oilT: Double?, oilP: Double?
}

struct SimRoutePoint: Equatable {
    var id: String
    var lat: Double, lon: Double
    var altFt: Double?
    /// A airport, I/V/N a fix, M a user point, P a traffic-pattern point (TAKEOFF, DOWNWIND…).
    var kind = ""
    var isAirport: Bool { kind == "A" }
    var isPattern: Bool { kind == "P" }
}

/// The loaded flight plan's summary (sent with the route, also while in MSFS's menus).
struct SimPlan: Equatable {
    var title = "", type = "", dep = "", dest = "", depName = "", destName = ""
    var cruiseFt: Double?
}

/// Receives the PC's flight data on 127.0.0.1:47615 (UDP, JSON). Always listening: it costs nothing while quiet.
/// `latest` is read at 100 Hz by the flight model; the published values below change a few times a second.
@MainActor @Observable
final class SimLink {
    static let port: UInt16 = 47615

    /// For the UI: a few times a second.
    private(set) var shown: SimData?
    private(set) var live = false
    private(set) var packetsPerSecond = 0
    /// What the stick is on the PC, as the PC last said ("vjoy 1", "xbox", "none", "").
    private(set) var pcStick = ""
    /// The games the PC has, from its agent every ~3 s while PC Viewer is connected (the Play page's shelf).
    private(set) var games: [PCGame] = []
    private(set) var gamesAt = 0.0
    /// When each game was asked to start, so its card can say "Starting…" until the PC reports it running.
    var launching: [String: Double] = [:]
    private(set) var status = "No flight data yet. It comes from the PC through PC Viewer: open the PC's screen there with MSFS running."

    /// Base button (1–8) that lights green while the sim's autopilot is on; nil for none.
    var autopilotButton: Int? = {
        let v = UserDefaults.standard.integer(forKey: "trim.simAPButton"); return v > 0 ? v : nil
    }() {
        didSet {
            UserDefaults.standard.set(autopilotButton ?? 0, forKey: "trim.simAPButton")
            if oldValue != autopilotButton { onAutopilotButtonMoved?(oldValue) }
        }
    }
    /// Told when the autopilot light should change: (button, autopilot on). Off is also sent when data stops.
    @ObservationIgnored var onAutopilot: ((Int, Bool) -> Void)?
    /// Every packet as it arrived, before anything is taken from it (the flight recorder).
    @ObservationIgnored var onPacket: (([String: Any]) -> Void)?
    @ObservationIgnored var onAutopilotButtonMoved: ((Int?) -> Void)?

    @ObservationIgnored private(set) var latest: SimData?
    @ObservationIgnored private(set) var latestAt = 0.0
    @ObservationIgnored private var hostStatus: (text: String, at: Double)?
    @ObservationIgnored private var session: Int?
    @ObservationIgnored private var seq = 0
    @ObservationIgnored private var count = 0
    @ObservationIgnored private var countFrom = 0.0
    @ObservationIgnored private var everData = false
    @ObservationIgnored private var apShown: Bool?
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var fd: Int32 = -1

    /// Fresh enough to fly on: the last packet is under 0.6 s old.
    var fresh: Bool { latest != nil && Date.timeIntervalSinceReferenceDate - latestAt < 0.6 }

    func start() {
        guard fd < 0 else { return }
        let s = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        guard s >= 0 else { status = "Couldn't open the flight data socket."; return }
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = SimLink.port.bigEndian
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        let ok = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(s, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        guard ok == 0 else {
            close(s)
            status = "Port \(SimLink.port) is taken (another copy of Trim?), so flight data can't arrive."
            return
        }
        fd = s
        let thread = Thread { [weak self] in
            var buf = [UInt8](repeating: 0, count: 65536)
            // the main thread takes whatever is newest when it gets round to it, never a queue of stale packets;
            // packets that carry a route are kept apart so a busy frame never drops one
            let box = PacketBox()
            while true {
                let n = recv(s, &buf, buf.count, 0)
                if n <= 0 { if n < 0 && errno == EINTR { continue }; break }
                guard let obj = try? JSONSerialization.jsonObject(with: Data(buf[0..<n])) as? [String: Any] else { continue }
                EFBState.receive(obj)   // the EFB packet comes once a second: read it before coalescing drops it
                if box.put(obj) {
                    DispatchQueue.main.async {
                        MainActor.assumeIsolated { for o in box.take() { self?.ingest(o) } }
                    }
                }
            }
        }
        thread.name = "Trim sim link"
        thread.qualityOfService = .userInteractive
        thread.start()
        timer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.publish() }
        }
    }

    @ObservationIgnored private var keptRoute: [SimRoutePoint]?
    @ObservationIgnored private var keptRouteVersion: Int?
    @ObservationIgnored private var keptPlan: SimPlan?

    private func ingest(_ obj: [String: Any]) {
        onPacket?(obj)
        let now = Date.timeIntervalSinceReferenceDate
        if let list = obj["games"] as? [[String: Any]] {
            let g = list.compactMap(PCGame.init)
            if g != games { games = g }
            gamesAt = now
            for game in g where game.running { launching[game.id] = nil }
        }
        guard let sim = obj["sim"] as? [String: Any] else { return }
        if let j = sim["joy"] as? String, j != pcStick { pcStick = j }
        if let st = sim["st"] as? String {
            hostStatus = (st, now)
            return
        }
        // several PC Viewer windows each pass the same packets on: keep each one once
        let s = (obj["s"] as? NSNumber)?.intValue, n = (obj["n"] as? NSNumber)?.intValue ?? 0
        if s == session && n <= seq && now - latestAt < 2 { return }
        session = s
        seq = n
        hostStatus = nil
        var data = SimData(sim)
        if let src = (obj["src"] as? String) ?? (sim["src"] as? String) { data.source = src }
        // the route comes every few seconds; keep it between those packets until the plan changes
        if let r = data.route {
            keptRoute = r
            keptRouteVersion = data.routeVersion
            keptPlan = data.plan
        } else if data.routeVersion != nil && data.routeVersion != keptRouteVersion {
            keptRoute = nil
            keptPlan = nil
        }
        if let p = data.plan { keptPlan = p }
        data.plan = keptPlan
        data.route = keptRoute
        latest = data
        latestAt = now
        everData = true
        count += 1
    }

    private func publish() {
        let now = Date.timeIntervalSinceReferenceDate
        if now - countFrom >= 1 {
            packetsPerSecond = count
            count = 0
            countFrom = now
        }
        let isLive = fresh
        if live != isLive { live = isLive }
        if isLive {
            if shown != latest { shown = latest }
            status = latest?.flying == false ? "MSFS is in the menus." : "Live from MSFS."
        } else {
            if let h = hostStatus, now - h.at < 6 {
                status = "The PC says: \(h.text)."
            } else if everData {
                status = "No flight data for \(Int(now - latestAt)) s. Paused, or PC Viewer closed?"
            }
        }
        // the autopilot light follows the sim while data comes in, and goes back to normal when it stops
        let ap: Bool? = isLive ? latest?.autopilot : nil
        if ap != apShown {
            apShown = ap
            if let b = autopilotButton { onAutopilot?(b, ap ?? false) }
        }
    }
}

/// Hands packets from the receive thread to the main thread: the newest plain packet, plus any that carried
/// something that must not be lost (the route, a status line). `put` says whether a hop needs scheduling.
private final class PacketBox: @unchecked Sendable {
    private let lock = NSLock()
    private var newest: [String: Any]?
    private var keep: [[String: Any]] = []
    private var scheduled = false

    func put(_ obj: [String: Any]) -> Bool {
        lock.lock(); defer { lock.unlock() }
        let sim = obj["sim"] as? [String: Any]
        if sim?["route"] != nil || sim?["plan"] != nil || sim?["st"] != nil || obj["games"] != nil { keep.append(obj) } else { newest = obj }
        if scheduled { return false }
        scheduled = true
        return true
    }

    func take() -> [[String: Any]] {
        lock.lock(); defer { lock.unlock() }
        var out = keep
        if let n = newest { out.append(n) }
        keep = []; newest = nil; scheduled = false
        return out
    }
}

/// One game on the PC (the agent's `games` packet).
struct PCGame: Equatable, Identifiable {
    let id: String
    let name: String
    let installed: Bool
    let running: Bool
    /// The PC launched it and is waiting for its process (up to ~3 minutes).
    let starting: Bool
    let via: String

    init?(_ d: [String: Any]) {
        guard let id = d["id"] as? String else { return nil }
        self.id = id
        name = d["name"] as? String ?? id
        installed = (d["installed"] as? Bool) ?? ((d["installed"] as? NSNumber)?.boolValue ?? false)
        running = (d["running"] as? Bool) ?? ((d["running"] as? NSNumber)?.boolValue ?? false)
        starting = (d["starting"] as? Bool) ?? ((d["starting"] as? NSNumber)?.boolValue ?? false)
        via = d["via"] as? String ?? ""
    }
}
