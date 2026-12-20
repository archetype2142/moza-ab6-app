import Foundation
import simd

typealias V3 = SIMD3<Double>

/// How the demos turn flight into force. The same knobs will drive real sim telemetry later.
struct SimFeel: Codable, Equatable {
    var gWeight = 0.6       // pitch gets heavier as G builds
    var speedWeight = 0.4   // both axes stiffen with airspeed
    var rollShare = 0.45    // how much of that weight roll gets (pitch always gets all of it)
    var turbulence = 0.7
    var buffet = 0.7        // stall buffet and overspeed flutter
    var guns = 0.5
    // live MSFS only
    var ground = 0.6        // runway rumble and the touchdown thump
    var engine = 0.4        // the engine's beat through the airframe
    var systems = 0.6       // gear and flaps moving, gear locking, gear down in the wind
    var centring = 0.5      // a spring to centre at any speed, so the stick never hangs limp (live MSFS)
    // the aircraft's nature (set by its profile, no knob)
    var gRange = 6.5        // G above 1 that loads the stick fully (a fighter's 7.5 G, a light single's 3.8)
    var stallOnWarning = true   // true: the stick only goes light when the sim calls a stall (fighters fly past
                                // the wing's book angle); false: it softens past the stall angle (light aircraft)

    init() {}

    // settings saved before a knob existed keep their values; the new knob starts at its default
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let d = SimFeel()
        gWeight = try c.decodeIfPresent(Double.self, forKey: .gWeight) ?? d.gWeight
        speedWeight = try c.decodeIfPresent(Double.self, forKey: .speedWeight) ?? d.speedWeight
        rollShare = try c.decodeIfPresent(Double.self, forKey: .rollShare) ?? d.rollShare
        turbulence = try c.decodeIfPresent(Double.self, forKey: .turbulence) ?? d.turbulence
        buffet = try c.decodeIfPresent(Double.self, forKey: .buffet) ?? d.buffet
        guns = try c.decodeIfPresent(Double.self, forKey: .guns) ?? d.guns
        ground = try c.decodeIfPresent(Double.self, forKey: .ground) ?? d.ground
        engine = try c.decodeIfPresent(Double.self, forKey: .engine) ?? d.engine
        systems = try c.decodeIfPresent(Double.self, forKey: .systems) ?? d.systems
        centring = try c.decodeIfPresent(Double.self, forKey: .centring) ?? d.centring
        gRange = try c.decodeIfPresent(Double.self, forKey: .gRange) ?? d.gRange
        stallOnWarning = try c.decodeIfPresent(Bool.self, forKey: .stallOnWarning) ?? d.stallOnWarning
    }
}

enum Demo: String, CaseIterable, Identifiable {
    case free, dogfight, storm, gforce, stall, ghost, dive
    var id: String { rawValue }

    var name: String {
        switch self {
        case .free: "Free flight"
        case .dogfight: "Dogfight"
        case .storm: "Into the storm"
        case .gforce: "Pull Gs"
        case .stall: "Stall"
        case .ghost: "Hands off"
        case .dive: "Dive and fire"
        }
    }

    var blurb: String {
        switch self {
        case .free: "Fly anywhere with every effect on. Trigger fires the guns, thumbstick sets speed."
        case .dogfight: "Four drones to hunt. Guns on the trigger; TGL for missiles, hold a lock, LAUNCH. Pinky is afterburner."
        case .storm: "Smooth air, then chop, gusts and lightning. Turbulence builds on both axes."
        case .gforce: "Hold 3, 5, 7, then 9 G. Pitch loads up with every G while roll stays light."
        case .stall: "Power to idle. The wing buffets, the stick goes slack and the nose drops."
        case .ghost: "Let go. Trim flies a roll and a loop by moving the stick itself. Grab it to take over."
        case .dive: "Controls stiffen as speed builds, flutter past the limit, then the guns."
        }
    }

    /// Seconds, nil for open-ended.
    var length: Double? {
        switch self {
        case .free, .dogfight: nil
        case .storm: 70
        case .gforce: 62
        case .stall: 55
        case .ghost: 46
        case .dive: 50
        }
    }
}

enum Weapon { case gun, missile }

struct Missile {
    var id: Int
    var pos: V3, vel: V3
    var target: Int?
    var age = 0.0
}

struct Bandit {
    var id: Int
    var pos: V3, fwd: V3, up: V3
    var speed: Double
    var health: Int
    var burning: Double?
    var seed: Double
}

/// What the HUD and the side rail read, published a few times a second.
struct FlyReadout: Equatable {
    var speedKt = 0.0, altFt = 0.0, g = 1.0, aoa = 0.0, heading = 0.0
    var pitchWeight = 1.0, rollWeight = 1.0
    var turbulence = 0.0, buffet = 0.0
    var ghost = false
}

/// A small arcade flight model, the demo scripts, and the forces they make. Runs at 100 Hz on the main actor;
/// the HUD reads its state directly each frame.
@MainActor @Observable
final class FlightSim {
    // published, low rate
    private(set) var demo: Demo = .free
    private(set) var running = false
    private(set) var caption = ""
    private(set) var elapsed = 0.0
    private(set) var readout = FlyReadout()
    private(set) var gTarget: Double?

    // the aircraft (read by the HUD every frame)
    @ObservationIgnored var pos = V3(0, 1500, 0)
    @ObservationIgnored var fwd = V3(0, 0, 1)
    @ObservationIgnored var up = V3(0, 1, 0)
    @ObservationIgnored var speed = 170.0          // m/s
    @ObservationIgnored var load = 1.0             // G
    @ObservationIgnored var aoa = 2.0              // degrees
    @ObservationIgnored var stall = 0.0            // 0…1
    @ObservationIgnored var turb = 0.0             // 0…1, current turbulence
    @ObservationIgnored var flash = 0.0            // lightning, 0…1
    @ObservationIgnored var bullets: [(p: V3, v: V3, age: Double)] = []
    @ObservationIgnored var clouds: [V3] = []
    /// Specks of air close around the aircraft; drawn as streaks, they show speed.
    @ObservationIgnored var streaks: [V3] = []
    /// The 3D view reads this from its own thread.
    @ObservationIgnored let sceneBox = SceneBox()
    /// Outside view, from behind the jet.
    var chase = false
    @ObservationIgnored var camPos = V3(0, 600, -30)
    @ObservationIgnored var camFwd = V3(0, 0, 1)
    @ObservationIgnored var camUp = V3(0, 1, 0)
    @ObservationIgnored var bandits: [Bandit] = []
    @ObservationIgnored var lastHit = 0.0
    private(set) var kills = 0
    @ObservationIgnored private var nextBandit = 0
    @ObservationIgnored private var respawnAt: [Double] = []
    @ObservationIgnored private var explosions = 0
    @ObservationIgnored private var lastExplosion = V3(0, 0, 0)

    // weapons and engine
    private(set) var weapon: Weapon = .gun
    private(set) var missilesLeft = 6
    @ObservationIgnored var missiles: [Missile] = []
    @ObservationIgnored var lockID: Int?
    @ObservationIgnored var lockProgress = 0.0
    @ObservationIgnored var afterburner = false
    /// Where the throttle comes from: a base axis the pilot has moved this session, or nil for the autothrottle.
    @ObservationIgnored var throttleAxis: Int?
    @ObservationIgnored private var nextMissile = 0
    @ObservationIgnored private var reloadAt = 0.0
    @ObservationIgnored private var launches = 0
    @ObservationIgnored private var held: Set<String> = []
    var locked: Bool { lockProgress >= 1 && lockID != nil }
    @ObservationIgnored var ghostTarget: SIMD2<Double>?
    @ObservationIgnored var force = SIMD2<Double>(0, 0)
    /// Live MSFS: what the forces read instead of the demo's own speed and stall maths (nil in the demos).
    struct LiveFeel { var speed: Double; var onset: Double; var flutter: Double }
    @ObservationIgnored var live: LiveFeel?
    /// Live MSFS data is arriving (and fresh enough to put force on).
    @ObservationIgnored private(set) var liveFresh = false
    @ObservationIgnored private var liveAltFt = 0.0
    @ObservationIgnored private var accTrend = SIMD2<Double>(0, 0)
    @ObservationIgnored private var accPower = 0.0
    @ObservationIgnored private var accPrimed = false
    @ObservationIgnored private var lastTitle = ""
    @ObservationIgnored private var frozenSince: Double?
    @ObservationIgnored private var accFast = SIMD2<Double>(0, 0)
    @ObservationIgnored private var accHpTrend = SIMD2<Double>(0, 0)
    @ObservationIgnored private var chopNoise = SIMD2<Double>(0, 0)
    /// What each part of the live force is right now (written to ~/Library/Logs/Trim/msfs-force.txt once a second).
    @ObservationIgnored private var parts: [(String, SIMD2<Double>)] = []
    @ObservationIgnored private var dumpAt = 0.0
    @ObservationIgnored private var wasOnGround = true
    @ObservationIgnored private var airVS = 0.0
    /// A page showing the flight (Fly, MSFS) is on screen.
    @ObservationIgnored private var viewers = 0
    private var viewing: Bool { viewers > 0 }
    /// Live MSFS is driving the aircraft and the forces right now (no demo running, data fresh, "Feel the sim" on).
    private(set) var liveNow = false
    @ObservationIgnored private var liveData: SimData?
    @ObservationIgnored private var lastGearPct = 0.0
    @ObservationIgnored private var lastFlaps = 0.0
    @ObservationIgnored private var gearMoving = 0.0
    @ObservationIgnored private var flapsMoving = 0.0
    @ObservationIgnored private var rumble = SIMD2<Double>(0, 0)
    @ObservationIgnored private var engineRough = SIMD2<Double>(0, 0)
    @ObservationIgnored private var tyreBuzz = SIMD2<Double>(0, 0)
    @ObservationIgnored private var jetRoar = SIMD2<Double>(0, 0)
    @ObservationIgnored private var airframe = SIMD2<Double>(0, 0)
    /// DCS is sending its own force feedback: Trim's own shakes step back (see `forces`).
    @ObservationIgnored private var dcsDriving = false
    @ObservationIgnored private var seamKick = SIMD2<Double>(0, 0)
    @ObservationIgnored private var rolled = 0.0          // metres rolled on the ground, for the paving seams
    @ObservationIgnored private var nextSeam = 4.0
    @ObservationIgnored private var mainsAt = 0.0
    @ObservationIgnored private var groundLevel = 0.0
    @ObservationIgnored private var enginePhase = 0.0
    @ObservationIgnored private var engineLevel = 0.0     // last engine shake size, for the log
    @ObservationIgnored private var liveHoldUntil = 0.0
    /// Why live force is held off, for the MSFS page (nil when it isn't).
    private(set) var liveNote: String?
    /// The sim's autopilot is moving the stick right now (the stick's pitch and roll go to the PC as centred then).
    private(set) var apFlying = false
    /// The pilot took the stick from the autopilot: it stays theirs until the autopilot is switched off and on.
    @ObservationIgnored private var apTakenOver = false
    @ObservationIgnored var stick = SIMD2<Double>(0, 0)
    @ObservationIgnored var shakeView = SIMD2<Double>(0, 0)

    var right: V3 { simd_normalize(simd_cross(up, fwd)) }
    var bank: Double { atan2(-right.y, up.y) }
    var pitch: Double { asin(max(-1, min(1, fwd.y))) }
    var heading: Double { atan2(fwd.x, fwd.z) }

    @ObservationIgnored private weak var model: AppModel?
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var lastTick = 0.0
    @ObservationIgnored private var throttle = 0.6
    var throttle_: Double { throttle }
    @ObservationIgnored private var speedTarget: Double? = 170
    @ObservationIgnored private var turbTarget = 0.0
    @ObservationIgnored private var gust = SIMD2<Double>(0, 0)
    @ObservationIgnored private var wingDrop = 0.0
    @ObservationIgnored private var jolt = SIMD2<Double>(0, 0)
    @ObservationIgnored private var phaseT = 0.0
    @ObservationIgnored private var lastGun = 0.0
    @ObservationIgnored private var ghostStick = SIMD2<Double>(0, 0)
    @ObservationIgnored private var takeover = 0.0
    /// The stick's speed smoothed over ~0.15 s: the engine's buzz averages out, a real grab doesn't.
    @ObservationIgnored private var ghostVel = SIMD2<Double>(0, 0)
    @ObservationIgnored private var takeoverNote = "none"
    @ObservationIgnored private var apAil = 0.0
    @ObservationIgnored private var apElev = 0.0
    @ObservationIgnored private var apGoal = SIMD2<Double>(0, 0)
    @ObservationIgnored private var ghostOn = false
    @ObservationIgnored private var lightningAt: [Double] = []
    @ObservationIgnored private var publishAt = 0.0
    @ObservationIgnored private var stallSeen = false
    @ObservationIgnored private var noteUntil = 0.0
    @ObservationIgnored private var ghostPush = SIMD2<Double>(0, 0)
    @ObservationIgnored private var ghostI = SIMD2<Double>(0, 0)
    @ObservationIgnored private let audio = FlightAudio()
    @ObservationIgnored private var thunder = 0
    var soundOn = UserDefaults.standard.object(forKey: "trim.flySound") as? Bool ?? true {
        didSet { UserDefaults.standard.set(soundOn, forKey: "trim.flySound") }
    }

    // MARK: - control

    /// Starts the clock (the app does this at launch, so live MSFS works on any page).
    func run(_ m: AppModel) {
        model = m
        if timer == nil {
            lastTick = Date.timeIntervalSinceReferenceDate
            let t = Timer(timeInterval: 0.01, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.tick() }
            }
            RunLoop.main.add(t, forMode: .common)
            timer = t
        }
    }

    func attach(_ m: AppModel) {
        run(m)
        viewers += 1
    }

    /// The Fly page went away: the demo stops; live MSFS carries on.
    func detach() {
        viewers = max(0, viewers - 1)
        if !viewing { audio.stop() }
        stop()
    }

    func select(_ d: Demo) {
        if running { stop() }
        demo = d
        resetAircraft()
        caption = d.blurb
    }

    func start() {
        guard let model else { return }
        if model.connected && !model.forceOn && !model.forceHalted { model.setForce(true) }
        resetAircraft()
        elapsed = 0
        phaseT = 0
        stallSeen = false
        lightningAt = demo == .storm ? [39.5, 44.2, 47.0, 51.3] : []
        ghostOn = demo == .ghost
        takeover = 0
        ghostStick = stick
        ghostPush = .zero
        ghostI = .zero
        running = true
        direct()
    }

    func stop() {
        running = false
        ghostOn = false
        ghostTarget = nil
        gTarget = nil
        turbTarget = 0
        model?.simForce = nil
        caption = demo.blurb
    }

    private func resetAircraft() {
        pos = V3(0, demo == .stall ? 1300 : 600, 0)
        fwd = V3(0, 0, 1); up = V3(0, 1, 0)
        speed = demo == .stall ? 135 : demo == .gforce ? 220 : 170
        speedTarget = speed
        throttle = 0.6
        load = 1; aoa = 2; stall = 0; turb = 0; turbTarget = 0; flash = 0
        bullets = []; clouds = []; jolt = .zero; gust = .zero
        bandits = []; respawnAt = []; kills = 0
        missiles = []; missilesLeft = 6; lockID = nil; lockProgress = 0; weapon = .gun
        camPos = pos - fwd * 32 + up * 8
        gTarget = nil
    }

    // MARK: - the loop

    private func tick() {
        let now = Date.timeIntervalSinceReferenceDate
        let dt = min(0.03, max(0.001, now - lastTick))
        lastTick = now
        guard let model else { return }
        stick = SIMD2(model.state.normalized(0), model.state.normalized(1))

        // live MSFS whenever its data is coming and no demo is flying
        let link = model.simLink
        // MSFS 2024's menus (career map, mission briefings) and the pause screen still say "in flight", but every
        // body acceleration reads exactly zero and G near zero, with made-up airspeeds (281 kt, overspeed on: the
        // stick shook in the menu, 2026-12-20). Real flight never holds all three at 0.000, so that's "not flying".
        let still = link.latest.map { $0.ax == 0 && $0.ay == 0 && $0.az == 0 && abs($0.g) < 0.3 } ?? false
        if still { if frozenSince == nil { frozenSince = now } } else { frozenSince = nil }
        let frozen = frozenSince.map { now - $0 > 0.4 } ?? false
        let wantLive = !running && model.feelSim && link.fresh && link.latest?.flying != false && !frozen
        if wantLive != liveNow {
            liveNow = wantLive
            if wantLive {
                if model.connected && !model.forceOn && !model.forceHalted { model.setForce(true) }
                live = nil; accPrimed = false; accPower = 0
                wasOnGround = link.latest?.onGround ?? true
                lastGearPct = link.latest?.gearPct ?? 0; lastFlaps = link.latest?.flaps ?? 0
            } else {
                live = nil; liveFresh = false; liveData = nil
                if apFlying { apFlying = false; ghostOn = false; ghostTarget = nil }
            }
        }
        if running {
            elapsed += dt
            if let len = demo.length, elapsed >= len { finish() } else { direct() }
        }
        if liveNow { follow(dt, model) } else if viewing || running { fly(dt, model) }
        if running && now < model.shakeGuardUntil {
            stop()
            note("Stopped: the stick started to oscillate, so Trim cut the force. Press Start to try again.")
        }
        // the shake guard cut a live session: hold off for 10 s rather than straight back into the same loop
        if liveNow && now < model.shakeGuardUntil && liveHoldUntil < model.shakeGuardUntil {
            liveHoldUntil = now + 10
        }
        let note: String? = liveNow && now < liveHoldUntil ? "The stick started to oscillate, so force is off for a few seconds." : nil
        if note != liveNote { liveNote = note }
        // live MSFS: force only while fresh data arrives; when it stops (paused, PC Viewer closed) the base ramps it out
        if running || (liveNow && liveFresh && now >= liveHoldUntil) { model.simForce = forces(dt, model) } else { model.simForce = nil; force = .zero }
        if !viewing { return }

        sceneBox.write(SceneSnap(camPos: camPos, camFwd: camFwd, camUp: camUp, pos: pos, fwd: fwd, up: up,
                                 throttle: throttle, chase: chase,
                                 bandits: bandits.map { BanditSnap(id: $0.id, pos: $0.pos, fwd: $0.fwd, up: $0.up,
                                                                   burning: $0.burning != nil, alive: true) },
                                 storm: clouds, stormLevel: turb, explosions: explosions, lastExplosion: lastExplosion,
                                 missiles: missiles.map { ($0.id, $0.pos, simd_normalize($0.vel)) },
                                 afterburner: afterburner, vapor: load > 5 || (load > 3.5 && speed > 220),
                                 stick: stick, twist: abs(model.state.normalized(5)) < 0.02 ? 0 : model.state.normalized(5)))
        let firing = model.isInputPressed("trigger.1") || model.isInputPressed("trigger.2")
        audio.set(.init(on: running && soundOn, speed: speed, throttle: throttle, turbulence: turb,
                        buffet: buffetLevel, load: load, firing: firing, stallWarning: aoa > 12.5 || stall > 0.2,
                        overspeed: speed > 285, thunder: thunder, volume: 0.8,
                        afterburner: afterburner, seeker: weapon == .missile ? (locked ? 2 : lockID != nil ? 1 : 0) : 0,
                        launches: launches))

        if now >= publishAt {
            publishAt = now + 1.0 / 12
            let pw = 1 + springs().y * 2.2, rw = 1 + springs().x * 2.2
            let alt = liveNow ? liveAltFt : pos.y * 3.281
            let r = FlyReadout(speedKt: (speed * 1.944).rounded(), altFt: (alt / 10).rounded() * 10,
                               g: (load * 10).rounded() / 10, aoa: aoa.rounded(), heading: heading,
                               pitchWeight: (pw * 10).rounded() / 10, rollWeight: (rw * 10).rounded() / 10,
                               turbulence: (turb * 20).rounded() / 20, buffet: (buffetLevel * 20).rounded() / 20,
                               ghost: ghostOn)
            if r != readout { readout = r }
        }
    }

    private func finish() {
        let d = demo
        stop()
        caption = "\(d.name) is over. Pick another demo, or press Start to fly it again."
    }

    // MARK: - flight model

    private func fly(_ dt: Double, _ model: AppModel) {
        func dz(_ v: Double, _ z: Double = 0.03) -> Double { abs(v) < z ? 0 : (v - (v > 0 ? z : -z)) / (1 - z) }
        let sx = dz(stick.x), sy = dz(stick.y)
        let twist = dz(model.state.normalized(5), 0.02)

        // turbulence: smoothed random gusts, faster chop on top
        turb += (turbTarget - turb) * min(1, dt * 0.6)
        let tau = 0.35
        gust += (-gust / tau) * dt + SIMD2(randn(), randn()) * sqrt(dt) * 0.9
        let gustNow = gust * turb

        let q = (speed / 120) * (speed / 120)              // dynamic pressure, 1 at 120 m/s
        let nAvail = min(9.5, 3.2 * q)                     // the wing's limit before it stalls
        var nCmd = up.y + sy * 8.5 + gustNow.y * 1.6
        let over = nCmd - nAvail
        stall += ((over > 0 ? min(1, over / 1.2) : 0) - stall) * min(1, dt * 4)
        nCmd = min(nCmd, nAvail)
        nCmd = max(nCmd, -0.5 * nAvail - 1)
        load += (nCmd - load) * min(1, dt * 8)
        aoa = min(16, 5 * load / max(q, 0.05)) + stall * 9

        // roll, yaw
        let eff = max(0.3, min(1.25, speed / 110))
        wingDrop += (-wingDrop * 1.5) * dt + randn() * sqrt(dt) * 2.5
        let p = (sx * 3.0 * eff * (1 - 0.5 * stall) + gustNow.x * 0.7 + wingDrop * stall * 1.4) * dt
        let rr = right
        up = simd_normalize(up * cos(p) + rr * sin(p))
        let yaw = twist * 0.35 * dt
        fwd = simd_normalize(fwd * cos(yaw) + right * sin(yaw))

        // the flight path bends toward lift plus gravity (no sideslip)
        let gPerp = V3(0, -1, 0) + fwd * fwd.y
        var a = (up * load + gPerp) * 9.81
        a += V3(0, -1, 0) * stall * 4                     // a stalled wing lets the nose fall
        let aLen = simd_length(a)
        if aLen > 1e-4 {
            let axis = simd_normalize(simd_cross(fwd, a))
            let ang = aLen / max(speed, 30) * dt
            fwd = rotate(fwd, axis, ang)
            up = rotate(up, axis, ang)
        }
        fwd = simd_normalize(fwd)
        up = simd_normalize(up - fwd * simd_dot(up, fwd))

        // energy
        // the base's slider (or dial) is the throttle in free flight and the dogfight, once it has been moved
        throttleAxis = [6, 7].first { model.axisIsLive($0) }
        let manual = (demo == .free || demo == .dogfight) && throttleAxis != nil
        if manual, let a = throttleAxis {
            speedTarget = nil
            throttle = max(0, min(1, (model.state.normalized(a) + 1) / 2))
        } else if speedTarget == nil && (demo == .free || demo == .dogfight) {
            speedTarget = speed
        }
        if let t = speedTarget {
            let drag = 0.00028 * speed * speed + 0.22 * load * load
            throttle = max(0, min(1, (t - speed) * 0.08 + (drag + 9.81 * fwd.y) / 21))
        }
        // boost: hold the pinky button, or push the throttle into the top detent
        afterburner = model.isInputPressed("nws") || (manual && throttle > 0.94)
        let thrust = throttle * 21 + (afterburner ? 17 : 0)
        let drag = 0.00028 * speed * speed + 0.22 * load * load
        speed = max(35, speed + (thrust - drag - 9.81 * fwd.y) * dt)
        if (demo == .free || demo == .dogfight || !running) && !manual, let t = speedTarget {
            speedTarget = max(70, min(340, t - dz(model.state.normalized(4), 0.15) * 50 * dt))
        }

        pos += fwd * speed * dt
        if pos.y < 60 {   // never crash: catch it and put it back up
            pos.y = 600
            fwd = simd_normalize(V3(fwd.x, 0, fwd.z) + V3(0, 0, 1e-6)); up = V3(0, 1, 0)
            note("Caught you before the ground. Back at 2,000 feet.")
        }

        // guns
        let firing = model.isInputPressed("trigger.1") || model.isInputPressed("trigger.2")
        let now = lastTick
        updateWeapons(dt, model)
        if firing && weapon == .gun && now - lastGun > 1.0 / 22 {
            lastGun = now
            let spread = V3(randn(), randn(), randn()) * 4
            bullets.append((pos + fwd * 6 - up * 1.5, fwd * (speed + 900) + spread, 0))
        }
        for i in bullets.indices { bullets[i].p += bullets[i].v * dt; bullets[i].age += dt }
        updateBandits(dt)
        bullets.removeAll { $0.age > 1.6 }
        updateCamera(dt)

        // storm clouds live around the aircraft while there's weather
        if turb > 0.05 || turbTarget > 0 {
            let want = Int(60 * min(1, max(turb, turbTarget)))
            clouds.removeAll { simd_dot($0 - pos, fwd) < -200 || simd_length($0 - pos) > 5000 }
            while clouds.count < want {
                let d = Double.random(in: 600...4500)
                let side = Double.random(in: -2500...2500), vert = Double.random(in: -500...700)
                clouds.append(pos + fwd * d + right * side + V3(0, vert, 0))
            }
        } else if !clouds.isEmpty {
            clouds.removeAll { simd_dot($0 - pos, fwd) < 0 }
        }
        updateStreaks()
        flash = max(0, flash - dt * 3)
        jolt *= exp(-dt / 0.12)
        let rattle = buffetLevel * 4 + turb * 3.5 + max(0, load - 4.5) * 0.7 + speed / 260 * 0.35
        shakeView = gustNow * 16 + jolt * 34 + SIMD2(randn(), randn()) * rattle
    }

    private func updateStreaks() {
        streaks.removeAll { simd_dot($0 - pos, fwd) < 2 || simd_length($0 - pos) > 420 }
        while streaks.count < 70 {
            let ahead = streaks.isEmpty ? Double.random(in: 10...400) : Double.random(in: 300...400)
            streaks.append(pos + fwd * ahead + right * Double.random(in: -110...110) + up * Double.random(in: -70...70))
        }
    }

    // MARK: - live MSFS

    /// Live MSFS: the aircraft and the feel inputs come from the sim instead of the demo flight model. The
    /// forces are the demos' own (`forces`), read through `live`: airspeed against the aircraft's cruise speed,
    /// angle of attack against its stall angle, red-line flutter, and bumps from the body's accelerations.
    private func follow(_ dt: Double, _ model: AppModel) {
        let link = model.simLink
        guard let d = link.latest, link.fresh else {
            // no data: everything settles, nothing is pushed
            liveFresh = false
            turb += (0 - turb) * min(1, dt * 2)
            stall += (0 - stall) * min(1, dt * 2)
            gust *= exp(-dt / 0.3)
            shakeView = .zero
            if let l = live { live = LiveFeel(speed: l.speed, onset: 0, flutter: 0) }
            updateCamera(dt)
            return
        }
        liveFresh = true
        liveData = d
        if d.title != lastTitle { lastTitle = d.title; model.aircraftTitleChanged(d.title) }
        func clamp01(_ v: Double) -> Double { max(0, min(1, v)) }
        let k = min(1, dt * 25)   // ~40 ms: smooths the steps between 30-60 Hz packets

        // attitude. MSFS: pitch negative nose up, bank positive left wing down. If the HUD's horizon tilts the
        // wrong way in a real turn, flip the sign of `b` here (and `p` for pitch).
        let p = -d.pitch * .pi / 180, b = -d.bank * .pi / 180, h = d.heading * .pi / 180
        let f = V3(sin(h) * cos(p), sin(p), cos(h) * cos(p))
        let up0 = V3(-sin(h) * sin(p), cos(p), -cos(h) * sin(p))
        let r0 = simd_normalize(simd_cross(up0, f))
        let u = up0 * cos(b) + r0 * sin(b)
        fwd = simd_normalize(fwd + (f - fwd) * k)
        up = simd_normalize(up + (u - up) * k)
        up = simd_normalize(up - fwd * simd_dot(up, fwd))

        speed += (d.ias * 0.5144 - speed) * k
        load += (min(12, max(-6, d.g)) - load) * k
        aoa += (d.aoa - aoa) * k
        throttle = max(0, min(1, d.throttle))
        afterburner = false
        liveAltFt = d.altFt
        pos.y = max(0, d.aglFt / 3.281)
        pos += V3(fwd.x, 0, fwd.z) * speed * dt

        // feel: the aircraft's own numbers in the demos' scale
        let vRef = d.vc > 30 ? d.vc : d.vs1 > 20 ? d.vs1 * 2.4 : 120
        let feelSpeed = 160 * d.ias / vRef
        var onset = 0.0, stalled = 0.0
        if !d.onGround && d.ias > 25 {
            if d.stallAoa > 2 {
                // a fighter flies well past the wing's book stall angle (the F/A-18 pulls 20°+ happily), so the
                // stick only goes light when the sim itself calls a stall; past the angle without it, a light buffet
                let r = d.aoa / d.stallAoa
                if model.simFeel.stallOnWarning {
                    onset = clamp01((r - 0.9) / 0.4) * (d.stallWarning ? 1 : 0.4)
                    stalled = d.stallWarning ? clamp01((r - 1) / 0.15) : 0
                } else {
                    onset = clamp01((r - 0.8) / 0.2)
                    stalled = clamp01((r - 1) / 0.15)
                }
            } else {
                onset = clamp01((d.aoa - 12) / 4)
                stalled = clamp01((d.aoa - 16) / 3)
            }
            if d.stallWarning { onset = max(onset, 0.5) }
        }
        stall += (stalled - stall) * min(1, dt * 4)
        var flutter = d.overspeed ? 0.6 : 0
        if d.vne > 30 { flutter = max(flutter, clamp01((d.ias - d.vne) / (0.08 * d.vne))) }
        let was = live ?? LiveFeel(speed: feelSpeed, onset: 0, flutter: 0)
        live = LiveFeel(speed: was.speed + (feelSpeed - was.speed) * k,
                        onset: was.onset + (onset - was.onset) * min(1, dt * 8),
                        flutter: was.flutter + (flutter - was.flutter) * min(1, dt * 8))

        // bumps: the body's lateral and vertical accelerations less their slow trend (1.5 s)
        // Only quick jolts count (roughly 2-10 Hz). Two high-pass stages: the pilot's own pulls and rolls build
        // over half a second or more and leave almost nothing, where the old 1.5 s trend called every manoeuvre
        // turbulence and shoved the stick slowly and hard (2026-12-20, F/A-18 at 590 kt).
        let a = SIMD2(d.ax, d.ay)
        if !accPrimed { accTrend = a; accFast = a; accHpTrend = .zero; accPrimed = true }
        accFast += (a - accFast) * min(1, dt / 0.025)           // smooths the steps between packets
        accTrend += (accFast - accTrend) * min(1, dt / 0.1)
        let hp1 = accFast - accTrend
        accHpTrend += (hp1 - accHpTrend) * min(1, dt / 0.1)
        let hp = hp1 - accHpTrend
        accPower += (simd_length_squared(hp) - accPower) * min(1, dt / 0.4)
        turb = clamp01((sqrt(accPower) - 2.5) / 8)               // ft/s²: below ~0.1 G of jolt, nothing
        gust = simd_clamp(SIMD2(hp.x * 0.6, -hp.y) / 25, SIMD2(repeating: -1), SIMD2(repeating: 1))

        // touchdown: one thump, sized by the sink rate just before (capped)
        if !d.onGround { airVS = d.vs }
        if d.onGround && !wasOnGround && airVS < -60 {
            jolt += SIMD2(0, -min(0.2, -airVS / 2500)) * min(1, model.simFeel.ground * 1.5)
        }
        wasOnGround = d.onGround

        followAutopilot(d, dt, model)

        jolt *= exp(-dt / 0.12)
        let rattle = buffetLevel * 4 + turb * 3.5 + max(0, load - 4.5) * 0.7
        shakeView = gust * turb * 16 + jolt * 34 + SIMD2(randn(), randn()) * rattle
        updateStreaks()
        updateCamera(dt)
    }

    /// With the sim's autopilot on, the stick flies itself: it glides to where the autopilot has the elevator and
    /// ailerons (the demos' "Hands off" hold, soft and rate-limited). Grab it and it's yours until the autopilot is
    /// cycled. Signs: elevator + (trailing edge up) is stick back, aileron + is stick right; if the stick moves the
    /// wrong way on the first flight, flip them here.
    private func followAutopilot(_ d: SimData, _ dt: Double, _ model: AppModel) {
        if !d.autopilot { apTakenOver = false }
        if apFlying && !ghostOn {
            // forces() let go: the pilot took over
            apTakenOver = true
            apFlying = false
            ghostTarget = nil
        }
        // on the ground too (2026-12-20: the user engaged the AP on the runway, MSFS swung the ailerons full
        // over and the stick sat still). The ±0.5 clamp below keeps a ground AP's full deflection gentle.
        let want = model.apMovesStick && d.autopilot && !apTakenOver
        if want {
            // "position" should be −1…1; if the sim sends ±16384 instead, scale it
            func unit(_ v: Double) -> Double { abs(v) > 1.5 ? v / 16384 : v }
            // The stick shows the AP's surfaces, as a real autopilot moves the yoke: in a steady turn it sits near
            // neutral with small corrections. Doubled so those corrections can be felt and seen (a C172's AP works
            // with 5–15% aileron); capped at half travel. Leaning with the bank was tried and turned down
            // (2026-12-20): the user wanted it realistic.
            apAil = unit(d.aileron); apElev = unit(d.elevator)
            let g = 2.0
            let goal = SIMD2(max(-0.5, min(0.5, apAil * g)), max(-0.5, min(0.5, apElev * g)))
            apGoal = goal
            if !apFlying {
                ghostStick = stick; ghostPush = .zero; ghostI = .zero; takeover = 0; ghostVel = .zero
                apFlying = true
                ghostOn = true
            }
            let delta = goal - ghostStick, step = 1.0 * dt
            ghostStick = simd_length(delta) <= step ? goal : ghostStick + delta / simd_length(delta) * step
            ghostTarget = ghostStick
        } else if apFlying {
            apFlying = false
            ghostOn = false
            ghostTarget = nil
        }
    }

    /// Once a second while live: the sim's numbers and each part of the force, for checking a flight afterwards.
    private func dumpLive(_ model: AppModel) {
        guard lastTick >= dumpAt, let d = liveData else { return }
        dumpAt = lastTick + 1
        let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Logs/Trim")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        func v(_ x: SIMD2<Double>) -> String { String(format: "x %+.3f y %+.3f", x.x, x.y) }
        var lines = [Date().description,
                     String(format: "ias %.0f g %.2f aoa %.1f/%.1f stall %@ gnd %@ ap %@ elev %.3f ail %.3f yoke %.3f,%.3f",
                            d.ias, d.g, d.aoa, d.stallAoa, d.stallWarning ? "Y" : "n", d.onGround ? "Y" : "n",
                            d.autopilot ? "Y" : "n", d.elevator, d.aileron, d.yokeX, d.yokeY),
                     String(format: "accel x %.2f y %.2f z %.2f  turb %.2f  stick %@  apFlying %@ ghost %@",
                            d.ax, d.ay, d.az, turb, v(stick), apFlying ? "Y" : "n", ghostOn ? "Y" : "n"),
                     String(format: "feel speed %.0f onset %.2f flutter %.2f stall %.2f", live?.speed ?? 0, live?.onset ?? 0, live?.flutter ?? 0, stall)]
        lines.append(String(format: "ap: wants stick %@ taken over %@ takeover %.2f bank %.1f goal x %+.3f y %+.3f last let-go: %@",
                            model.apMovesStick ? "Y" : "n", apTakenOver ? "Y" : "n", takeover, d.bank, apGoal.x, apGoal.y, takeoverNote))
        lines.append(String(format: "G load %.2f", load))
        lines.append("source \(d.source) title \(d.title)  DCS force relay: \(model.dcsForce.active ? "on" : "off") lines \(model.dcsForce.count) running \(model.dcsForce.runningEffects)\(dcsDriving ? "  Trim shakes stepped back" : "")")
        lines.append(String(format: "ground gs %.1f kt rolled %.0f m rumble %.3f", d.groundKt, rolled, groundLevel))
        lines.append(String(format: "engine rpm %.0f n1 %.1f thr %.2f starter %@ shake %.3f", d.rpm, d.n1, d.throttle,
                            d.starter == true ? "Y" : "n", engineLevel))
        lines += parts.map { "\($0.0): \(v($0.1))" }
        lines.append("sent: \(v(model.forceNow))")
        let ffb = model.ffb
        lines.append("ffb: on \(model.forceOn) halted \(model.forceHalted) blocks \(String(describing: ffb.streamBlocks)) magnitudes \(ffb.lastSent) sends \(ffb.streamSends) failures \(ffb.streamFailures) error \(ffb.lastError ?? "none")")
        lines.append("base: " + model.base.sorted { "\($0.key)" < "\($1.key)" }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))
        try? lines.joined(separator: "\n").appending("\n").write(to: dir.appendingPathComponent("msfs-force.txt"), atomically: true, encoding: .utf8)
    }

    /// The live-only effects: runway, engine, gear and flaps. Each is small and capped; the final clamp and the
    /// base's envelope still apply.
    private func liveEffects(_ d: SimData, _ dt: Double, _ f: SimFeel, _ t: Double) -> SIMD2<Double> {
        var out = SIMD2<Double>(0, 0)
        // runway. Was a faint 0.015–0.085 hum that the engine's idle buzz covered completely at taxi speed
        // (2026-12-20). Now two parts, both with the "Runway and touchdown" slider:
        //  - texture: a fine, quick rumble from the tyres, ~0.05 at a 10 kt taxi growing to ~0.15 on the takeoff roll
        //  - seams: the thud-thud of the paving joints every 5–8 m, nose wheel then main wheels 1.7 m later, so the
        //    beat speeds up as you roll faster (about one a second at a walking-pace taxi)
        rumble += (-rumble / 0.025) * dt + SIMD2(randn(), randn()) * sqrt(dt) * 9   // about unit size (gear and flaps)
        tyreBuzz += (-tyreBuzz / 0.008) * dt + SIMD2(randn(), randn()) * sqrt(dt) * 16
        seamKick *= exp(-dt / 0.045)
        var ground = SIMD2<Double>(0, 0)
        if d.onGround && d.groundKt > 1 {
            let s = min(1, d.groundKt / 60)
            ground += SIMD2(tyreBuzz.x * 0.5, tyreBuzz.y) * (0.04 + 0.11 * s) * f.ground
            rolled += d.groundKt * 0.5144 * dt
            if rolled >= nextSeam {
                seamKick += SIMD2(randn() * 0.3, -1) * (0.07 + 0.09 * s) * f.ground
                mainsAt = rolled + 1.7
                nextSeam = rolled + 5 + Double.random(in: 0...3)
            }
            if mainsAt > 0 && rolled >= mainsAt {
                seamKick += SIMD2(randn() * 0.3, -0.7) * (0.06 + 0.08 * s) * f.ground
                mainsAt = 0
            }
            ground += seamKick
        } else {
            seamKick = .zero; mainsAt = 0
        }
        if dcsDriving { ground *= 0.6 }
        groundLevel = simd_length(ground)
        out += ground
        // engine. Until 2026-12-20 this was about 0.002 of the base's torque at idle: nothing you could feel with
        // the engine running on the runway. Now, at the default Engine setting (0.4):
        //   piston: the firing beat (half the shaft rate, 3–22 Hz) ~0.09 at idle growing to ~0.16 at full
        //   throttle, plus an uneven roughness; while cranking and catching (starter, or below ~650 rpm) a big
        //   irregular shudder that settles once it runs. Turbine: a smooth fine hum.
        let k = f.engine * 1.4      // the Engine slider at 100% gives ~0.22 at idle, ~0.39 at full power
        engineRough += (-engineRough / 0.012) * dt + SIMD2(randn(), randn()) * sqrt(dt) * 8
        var eng = SIMD2<Double>(0, 0)
        if d.n1 < 1 && (d.rpm > 30 || d.starter == true) {
            let hz = max(3, min(22, d.rpm / 120))
            enginePhase = (enginePhase + dt * 2 * .pi * hz).truncatingRemainder(dividingBy: 2 * .pi)
            let spin = min(1, d.rpm / 300)
            // Idle shook harder than full power (2026-12-20, C172 at 625 rpm): the slow idle beat (~5 Hz) moves
            // the stick far more than the same force at 22 Hz, and the "catching" shudder ran up to 700 rpm, which is
            // just a normal idle. Now the beat's force shrinks with its frequency so idle is a soft patter and full
            // power the strongest buzz, and the big shudder is only for the starter and an engine spinning up or
            // dying below ~450 rpm.
            let catching: Double = d.starter == true ? 1 : max(0, min(1, (450 - d.rpm) / 300)) * spin
            let freqScale: Double = max(0.12, min(1, pow(hz / 20, 1.5)))
            let beat: Double = (0.16 + 0.12 * d.throttle) * spin * k * freqScale * sin(enginePhase)
            let roughSize: Double = (0.02 + 0.22 * catching) * k
            eng += SIMD2<Double>(0.45, 1) * beat
            eng += SIMD2<Double>(engineRough.x * 0.6, engineRough.y) * roughSize
        } else if d.n1 > 5 {
            // turbine (2026-12-20, F/A-18 "feels like a toy": the jet gave ~0.01 of hum). A fine whine, a deep roar
            // that builds from ~60% N1 to full power, and the afterburner (throttle past ~90%) as a heavy rumble.
            jetRoar += (-jetRoar / 0.02) * dt + SIMD2(randn(), randn()) * sqrt(dt) * 10
            let p: Double = max(0, min(1, (d.n1 - 60) / 40))
            let whine: Double = sin(t * 2 * .pi * 19) * 0.04 * (0.3 + d.n1 / 100) * k
            let ab: Double = d.throttle > 0.9 ? min(1, (d.throttle - 0.9) / 0.08) * 0.16 : 0
            let roarSize: Double = (0.10 * p + ab) * k
            eng += SIMD2<Double>(0.3, 1) * whine
            eng += SIMD2<Double>(jetRoar.x * 0.5, jetRoar.y) * roarSize
        }
        // DCS: its modules shake the stick themselves (engine, guns, stall), so Trim's engine is only a trace
        if dcsDriving { eng *= 0.15 }
        let engLen = simd_length(eng)
        if engLen > 0.45 { eng *= 0.45 / engLen }
        engineLevel = min(engLen, 0.45)
        out += eng
        // gear and flaps: a rumble while they move, a clunk as the gear locks, and buffet from gear hanging in the wind
        let gearRate = abs(d.gearPct - lastGearPct) / max(dt, 0.001)
        gearMoving += ((gearRate > 0.02 ? 1 : 0) - gearMoving) * min(1, dt * 6)
        if (lastGearPct < 0.98 && d.gearPct >= 0.98) || (lastGearPct > 0.02 && d.gearPct <= 0.02) {
            jolt += SIMD2(0, 0.07 * f.systems)
        }
        lastGearPct = d.gearPct
        let flapRate = abs(d.flaps - lastFlaps) / max(dt, 0.001)
        flapsMoving += ((flapRate > 0.01 ? 1 : 0) - flapsMoving) * min(1, dt * 6)
        lastFlaps = d.flaps
        let windy = d.onGround ? 0 : min(1, (live?.speed ?? 0) / 160)
        let shake = gearMoving * 0.035 + flapsMoving * 0.02 + (d.gearPct > 0.5 ? 0.012 * windy : 0)
        out += SIMD2(rumble.x * 0.5, rumble.y) * shake * f.systems
        return out
    }

    // MARK: - forces

    /// Extra spring stiffness per axis (0…1+), from G and airspeed.
    private func springs() -> SIMD2<Double> {
        guard let model else { return .zero }
        let f = model.simFeel
        let s = live?.speed ?? speed
        let q = min(2.2, (s / 160) * (s / 160))
        let fromSpeed = f.speedWeight * max(0, q - 0.3) * 0.8
        let fromG = f.gWeight * max(0, min(1.3, (load - 1) / 6.0)) * 1.2
        let slack = 1 - 0.75 * stall
        let k = SIMD2((fromSpeed * f.rollShare * 1.2) * slack, (fromSpeed + fromG) * slack)
        // live MSFS: never less than a gentle centring, even parked (the airflow springs build on top of it)
        if live != nil { return simd_max(k, SIMD2(repeating: 0.5 * f.centring)) }
        return k
    }

    var buffetLevel: Double {
        if let l = live { return max(l.onset, stall, l.flutter) }
        let onset = max(0, min(1, (aoa - 11) / 5))
        let flutter = max(0, min(1, (speed - 275) / 40))
        return max(onset, stall, flutter)
    }

    private func forces(_ dt: Double, _ model: AppModel) -> SIMD2<Double> {
        dcsDriving = liveNow && model.dcsForce.active
        let f = model.simFeel
        let t = lastTick
        var out = SIMD2<Double>(0, 0)

        if ghostOn, let target = ghostTarget {
            // the stick flies itself: a soft, well-damped hold toward where Trim wants it. The push is
            // rate-limited too, so the loop can't wind itself up into a shake.
            let err = target - stick
            // the integral slowly finds whatever push the base's own spring needs, so the stick gets there
            // without a stiff (shaky) gain
            ghostI = simd_clamp(ghostI + err * dt * 1.1, SIMD2(repeating: -0.6), SIMD2(repeating: 0.6))
            let want = target * 0.6 + err * 0.8 + ghostI - model.hold.vel * 0.18
            let d = want - ghostPush, step = 1.6 * dt
            ghostPush = simd_length(d) <= step ? want : ghostPush + d / simd_length(d) * step
            out += ghostPush
            // the pilot takes over by moving the stick away from where Trim is taking it (or holding it far off)
            // (2026-12-20: with the stronger engine shake, the raw speed jittered enough to read as a grab and the
            // stick let go of the autopilot within seconds; the smoothed speed doesn't)
            ghostVel += (model.hold.vel - ghostVel) * min(1, dt / 0.15)
            let fighting = simd_length(err) > 0.35 && simd_dot(ghostVel, err) < -0.4
            let heldOff = simd_length(err) > 0.7
            takeover = fighting ? takeover + dt : heldOff ? takeover + dt * 0.25 : max(0, takeover - dt)
            if takeover > 0.4 {
                takeoverNote = String(format: "%@ err %.2f,%.2f vel %.2f,%.2f", fighting ? "fighting" : "held off",
                                      err.x, err.y, ghostVel.x, ghostVel.y)
                ghostOn = false
                ghostTarget = nil
                note("You have control. Fly it out from here.")
            }
        } else if dcsDriving {
            // DCS is driving the stick's feel itself (its own FFB, relayed): its springs, trim and forces replace
            // Trim's spring and G model. Trim's own shakes below step back so the two don't pile up (2026-12-20: the
            // Su-25T shook constantly, Trim's jet roar at 88% N1 on top of DCS's own effects): engine to 15%,
            // turbulence to 30%, buffet and the airframe hum and rattle off. The runway stays at 60%: DCS has none.
        } else if liveNow, let l = live {
            // live MSFS: the force builds over the whole travel instead of saturating a third of the way out,
            // and pulling G loads the stick by itself (a fighter's force per G), so 7 G takes a real pull
            let c = f.centring / 0.5
            let sf = max(0, min(1, ((l.speed / 160) * (l.speed / 160) - 0.2) / 1.3))
            let slack = 1 - 0.75 * stall
            // G now stiffens the stick as well as pushing it back (2026-12-20: "as I pull harder Gs it's harder to
            // pull", like the Fly demo). Before, G only added a steady forward push and the gradient never changed,
            // so the jet felt the same at 1 G and 6 G. Now: stiffness = centring + speed + G, the spring is
            // progressive (stiffer the further out), and a smaller per-G push stays on top. F/A-18 as tuned: ~0.15
            // for a light pull at 1 G, ~0.75 holding 4 G, the 0.9 ceiling from ~5 G. Full travel is still reachable
            // by hand: the ceiling is a firm push, not a wall.
            let flying = liveData.map { !$0.onGround && $0.ias > 40 } ?? false
            let gw = f.gWeight / 0.6
            let gLoad = flying ? max(-0.25, min(1.3, (load - 1) / max(1, f.gRange))) : 0
            let gStiff = 0.5 * gw * max(0, gLoad)
            let kx = (0.15 * c + 0.3 * (f.speedWeight / 0.4) * (f.rollShare / 0.45) * sf + gStiff * (f.rollShare / 0.45) * 0.4) * slack
            let ky = (0.2 * c + 0.3 * (f.speedWeight / 0.4) * sf + gStiff) * slack
            let perG = 0.25 * gw * gLoad * slack
            func prog(_ v: Double) -> Double { v * (1 + 0.9 * abs(v)) }
            out += SIMD2(-kx * prog(stick.x), -ky * prog(stick.y) - perG)
            // breakout: a fly-by-wire stick (and a heavy yoke) takes a definite push to leave centre, then the
            // gradient takes over. Only profiles firmer than a light aircraft get it (F/A-18 ≈ 0.05).
            let bo = max(0, f.centring - 0.35) * 0.2
            if bo > 0 { out -= SIMD2(tanh(stick.x / 0.06), tanh(stick.y / 0.06)) * bo * slack }
        } else {
            // heavier controls: a spring on top of the base's own, scaled by G and speed
            let k = springs()
            out -= SIMD2(k.x * stick.x, k.y * stick.y) * 3.0
        }
        let held = out

        // turbulence: gusts push the stick around, chop taps it (live MSFS: never more than a third of the range)
        let chop = sin(t * 2 * .pi * 11.3 + sin(t * 3.1) * 2) * 0.11
        var bumps = (gust * 0.5 + SIMD2(chop * 0.7, chop * 1.3)) * turb * f.turbulence * 2.2
        if liveNow {
            // live: quick light taps that follow the jolts, never a slow shove
            chopNoise += (-chopNoise / 0.03) * dt + SIMD2(randn(), randn()) * sqrt(dt) * 8   // about unit size
            bumps = (SIMD2(chopNoise.x * 0.5, chopNoise.y) * 0.08 + gust * 0.1) * turb * (f.turbulence / 0.7)
            bumps = simd_clamp(bumps, SIMD2(repeating: -0.15), SIMD2(repeating: 0.15))
            if dcsDriving { bumps *= 0.3 }
        }
        out += bumps

        // buffet and flutter: a fast shudder, mostly in pitch
        let b = dcsDriving ? 0 : buffetLevel
        if b > 0 {
            let s = sin(t * 2 * .pi * 14.5) * 0.7 + sin(t * 2 * .pi * 9.2) * 0.3
            out += SIMD2(s * 0.4, s) * b * 0.5 * f.buffet
        }

        // guns: a rattle while the trigger is held
        if afterburner {
            let a = sin(t * 2 * .pi * 31) * 0.5 + sin(t * 2 * .pi * 17.5) * 0.5
            out += SIMD2(a * 0.015, a * 0.03)
        }
        if running && weapon == .gun && (model.isInputPressed("trigger.1") || model.isInputPressed("trigger.2")) {
            let r = sin(t * 2 * .pi * 18) > 0 ? 1.0 : -1.0
            out += SIMD2(randn() * 0.03, r * 0.1 + 0.04) * f.guns * 1.4
        }

        var fx = SIMD2<Double>(0, 0)
        if liveNow, let d = liveData { fx = simd_clamp(liveEffects(d, dt, f, t), SIMD2(repeating: -0.25), SIMD2(repeating: 0.25)) }
        out += fx
        if liveNow {
            parts = [("hold/AP", held), ("bumps", bumps), ("effects", fx), ("jolt", jolt), ("total", out)]
            dumpLive(model)
        }

        // the airframe: a faint hum that grows with speed, so the stick never feels dead
        let hum = dcsDriving ? 0 : sin(t * 2 * .pi * 23) * 0.025 * min(1.5, (live?.speed ?? speed) / 220)
        out += SIMD2(hum * 0.5, hum)
        // live: air loads rattle the airframe as dynamic pressure builds (fast and low shakes; slow and high doesn't)
        if liveNow, !dcsDriving, let d = liveData, !d.onGround {
            airframe += (-airframe / 0.015) * dt + SIMD2(randn(), randn()) * sqrt(dt) * 11
            let q = (d.ias / 350) * (d.ias / 350)
            let size = 0.03 * min(2.5, max(0, q - 0.3)) * (f.turbulence / 0.5)
            out += SIMD2(airframe.x * 0.5, airframe.y) * size
        }

        out += jolt
        force = out
        return out
    }

    // MARK: - the demos

    // MARK: - drones

    private func spawnBandit() {
        let heading = Double.random(in: 0..<(2 * .pi))
        let f = V3(sin(heading), 0, cos(heading))
        var p = pos + fwd * Double.random(in: 1600...3200) + right * Double.random(in: -1400...1400)
        p.y = max(350, min(1600, pos.y + Double.random(in: -250...350)))
        bandits.append(Bandit(id: nextBandit, pos: p, fwd: f, up: V3(0, 1, 0), speed: Double.random(in: 165...205),
                              health: 7, burning: nil, seed: Double.random(in: 0...100)))
        nextBandit += 1
    }

    private func updateBandits(_ dt: Double) {
        guard demo == .dogfight && running else {
            if !bandits.isEmpty { bandits = [] }
            return
        }
        let now = lastTick
        respawnAt.removeAll { at in
            if now >= at { spawnBandit(); return true }
            return false
        }
        while bandits.count + respawnAt.count < 4 { spawnBandit() }

        var gone: [Int] = []
        for i in bandits.indices {
            var b = bandits[i]
            if let burnt = b.burning {
                // going down: nose drops, it rolls, smoke trails behind
                b.burning = burnt + dt
                b.fwd = simd_normalize(b.fwd + V3(0, -1, 0) * dt * 0.45)
                b.up = rotate(b.up, b.fwd, 3.2 * dt)
                b.up = simd_normalize(b.up - b.fwd * simd_dot(b.up, b.fwd))
                b.pos += b.fwd * b.speed * dt
                if burnt > 6 || b.pos.y < 15 {
                    explosions += 1
                    lastExplosion = b.pos
                    let d = simd_length(b.pos - pos)
                    if d < 3000 { thunder += 1 }
                    if d < 700 { jolt += SIMD2(Double.random(in: -0.15...0.15), 0.15) * (1 - d / 700) }
                    gone.append(i)
                    respawnAt.append(now + 6)
                }
            } else {
                // weave, hold a band of altitude, and stay in the fight
                let toMe = pos - b.pos
                var yaw = 0.32 * sin(now * 0.27 + b.seed) + 0.12 * sin(now * 0.71 + b.seed * 2)
                if simd_length(toMe) > 4200 {
                    let flat = simd_normalize(V3(toMe.x, 0, toMe.z))
                    let side = simd_dot(simd_cross(V3(0, 1, 0), b.fwd), flat)
                    yaw = side > 0 ? 0.35 : -0.35
                }
                b.fwd = rotate(b.fwd, V3(0, 1, 0), yaw * dt)
                let climb = max(-0.25, min(0.25, (900 + sin(b.seed) * 300 - b.pos.y) * 0.0015))
                b.fwd.y += (climb - b.fwd.y) * min(1, dt * 0.8)
                b.fwd = simd_normalize(b.fwd)
                let r = simd_normalize(simd_cross(V3(0, 1, 0), b.fwd))
                b.up = simd_normalize(V3(0, 1, 0) + r * yaw * 1.8)
                b.pos += b.fwd * b.speed * dt
                // hits: a bullet's path this tick passing within the airframe
                var hit = false
                bullets.removeAll { bl in
                    let a = bl.p - bl.v * dt, ab = bl.v * dt
                    let tt = max(0, min(1, simd_dot(b.pos - a, ab) / simd_dot(ab, ab)))
                    if simd_length(a + ab * tt - b.pos) < 11 { hit = true; b.health -= 1; return true }
                    return false
                }
                if hit {
                    lastHit = now
                    if b.health <= 0 {
                        b.burning = 0
                        kills += 1
                        note(kills == 1 ? "Splash one! Smoke and down." : "Splash \(kills).")
                    }
                }
            }
            bandits[i] = b
        }
        for i in gone.reversed() { bandits.remove(at: i) }
    }

    // MARK: - weapons

    private func pressedNow(_ key: String, _ model: AppModel) -> Bool {
        let down = model.isInputPressed(key)
        defer { if down { held.insert(key) } else { held.remove(key) } }
        return down && !held.contains(key)
    }

    private func updateWeapons(_ dt: Double, _ model: AppModel) {
        let now = lastTick
        // TGL switches gun / missile
        if pressedNow("tgl", model) {
            weapon = weapon == .gun ? .missile : .gun
            lockID = nil; lockProgress = 0
            note(weapon == .missile ? "Missiles. Put a target inside the circle and hold it there to lock." : "Guns.")
        }
        if missilesLeft < 6 && now >= reloadAt { missilesLeft += 1; reloadAt = now + 8 }

        // the seeker: the drone nearest the nose inside 10°, within 5 km, held there for 1.2 s
        if weapon == .missile {
            var best: (id: Int, ang: Double)?
            for b in bandits where b.burning == nil {
                let d = b.pos - pos, dist = simd_length(d)
                guard dist < 5200 else { continue }
                let ang = acos(max(-1, min(1, simd_dot(d / dist, fwd))))
                if ang < (b.id == lockID ? 0.24 : 0.175), ang < (best?.ang ?? .infinity) { best = (b.id, ang) }
            }
            if let best {
                if best.id == lockID { lockProgress = min(1, lockProgress + dt / 1.2) } else { lockID = best.id; lockProgress = 0 }
            } else { lockID = nil; lockProgress = 0 }
        }

        // LAUNCH (or the trigger, in missile mode) fires at the lock. Every key is read every tick, so
        // press edges stay right.
        let launchHit = pressedNow("launch", model)
        let t1 = pressedNow("trigger.1", model), t2 = pressedNow("trigger.2", model)
        if launchHit || (weapon == .missile && (t1 || t2)) {
            if weapon == .gun { note("Switch to missiles first: press TGL.") }
            else if missilesLeft == 0 { note("Out of missiles. One comes back every 8 seconds.") }
            else if !locked { note("No lock. Hold a target in the circle until it says LOCK.") }
            else {
                missilesLeft -= 1
                if reloadAt < now { reloadAt = now + 8 }
                missiles.append(Missile(id: nextMissile, pos: pos - up * 2 + right * (nextMissile % 2 == 0 ? 3 : -3),
                                        vel: fwd * speed, target: lockID))
                nextMissile += 1
                launches += 1
                jolt += SIMD2(nextMissile % 2 == 0 ? 0.05 : -0.05, 0.08)
                note("Fox two.")
            }
        }

        // missiles: boost to 650 m/s and steer at where the target will be
        var gone: [Int] = []
        for i in missiles.indices {
            var m = missiles[i]
            m.age += dt
            let spd = min(680, simd_length(m.vel) + 420 * dt)
            var dir = simd_normalize(m.vel)
            if let tid = m.target, let b = bandits.first(where: { $0.id == tid }) {
                let dist = simd_length(b.pos - m.pos)
                let aim = b.pos + b.fwd * b.speed * (dist / spd)
                let want = simd_normalize(aim - m.pos)
                let ang = acos(max(-1, min(1, simd_dot(want, dir))))
                if ang > 1e-4 {
                    let axis = simd_normalize(simd_cross(dir, want))
                    dir = rotate(dir, axis, min(ang, 1.1 * dt))
                }
                if dist < 22, let k = bandits.firstIndex(where: { $0.id == tid }), bandits[k].burning == nil {
                    bandits[k].burning = 0
                    bandits[k].health = 0
                    kills += 1
                    lastHit = now
                    explosions += 1; lastExplosion = m.pos
                    thunder += 1
                    note("Splash \(kills)! Missile kill.")
                    gone.append(i)
                    continue
                }
            }
            m.vel = dir * spd
            m.pos += m.vel * dt
            if m.age > 9 || m.pos.y < 5 {
                explosions += 1; lastExplosion = m.pos
                gone.append(i)
                continue
            }
            missiles[i] = m
        }
        for i in gone.reversed() { missiles.remove(at: i) }
    }

    private func updateCamera(_ dt: Double) {
        if chase {
            let target = pos - fwd * 32 + up * 8
            camPos += (target - camPos) * min(1, dt * 7)
            camFwd = simd_normalize(pos + fwd * 70 - camPos)
            camUp = simd_normalize(camUp + (up - camUp) * min(1, dt * 5))
        } else {
            camPos = pos + up * 0.9
            camFwd = fwd
            camUp = up
        }
        camUp = simd_normalize(camUp - camFwd * simd_dot(camUp, camFwd))
    }

    private func say(_ s: String) {
        guard lastTick >= noteUntil, caption != s else { return }
        caption = s
    }

    /// A message that outranks the script for a few seconds.
    private func note(_ s: String) {
        caption = s
        noteUntil = lastTick + 3.5
    }

    private func direct() {
        let t = elapsed
        switch demo {
        case .dogfight:
            turbTarget = 0.08
            speedTarget = speedTarget ?? 200
            if kills == 0 { say("Guns: put the diamond on your aim mark and squeeze. Missiles: press TGL, hold a drone in the circle until LOCK, press LAUNCH.") }
            else { say("\(kills) down. Keep hunting.") }

        case .free:
            turbTarget = 0.1
            say("Fly anywhere. Base slider is the throttle (top = afterburner); pinky also boosts. Trigger fires the guns.")

        case .storm:
            speedTarget = 170
            switch t {
            case ..<8: turbTarget = 0.06; say("Calm air. Only the faintest bumps.")
            case ..<20: turbTarget = 0.25; say("Light chop: small, quick taps in your hand.")
            case ..<35: turbTarget = 0.6; say("Moderate turbulence. Gusts start pushing the stick around.")
            case ..<55: turbTarget = 1; say("Severe. Hold your heading through the bumps.")
            default: turbTarget = 0.08; say("Out the other side. Calm again.")
            }
            if let next = lightningAt.first, t >= next {
                lightningAt.removeFirst()
                flash = 1
                thunder += 1
                jolt = SIMD2(Double.random(in: -0.18...0.18), Double.random(in: 0.12...0.22))
            }

        case .gforce:
            speedTarget = 230
            turbTarget = 0.08
            let steps: [(Double, Double, String)] = [
                (0, 0, "Wings level at 450 knots. Roll is light; feel it."),
                (6, 3, "Roll into a turn and pull to 3 G. Hold it in the bracket."),
                (20, 5, "5 G. Pitch is getting heavier; roll stays light."),
                (34, 7, "7 G. Squeeze. The screen narrows as the blood leaves your head."),
                (48, 9, "9 G. That's the wall. Then ease off."),
                (58, 0, "Relax. Wings level."),
            ]
            if let s = steps.last(where: { t >= $0.0 }) {
                gTarget = s.1 > 0 ? s.1 : nil
                say(s.2)
            }

        case .stall:
            turbTarget = 0.1
            switch t {
            case ..<4: speedTarget = 135; say("Level at 260 knots. Throttle comes back to idle in a moment.")
            case ..<36:
                speedTarget = nil; throttle = 0
                if stall > 0.35 { stallSeen = true }
                if stallSeen { say("Stall. The stick goes light and the nose drops. Push forward to recover.") }
                else if aoa > 10 { say("Feel that shudder? The wing is about to give up.") }
                else { say("Idle power. Keep pulling to hold the nose on the horizon.") }
            default:
                speedTarget = 190
                say("Full power. Ease back to level flight.")
            }

        case .ghost:
            speedTarget = t > 27 && t < 38 ? 260 : 180
            turbTarget = 0.05
            guard ghostOn else {
                ghostTarget = nil
                say("You have control. Fly it out from here.")
                return
            }
            var goal: SIMD2<Double>
            switch t {
            case ..<5: goal = level(); say("Let go of the stick. Trim is flying.")
            case ..<12: goal = holdBank(60, pull: 0.22); say("A turn to the right: the stick leans over and pulls.")
            case ..<19: goal = holdBank(-60, pull: 0.22); say("And reverse to the left.")
            case ..<22: goal = level(); say("Wings level. Now a roll.")
            case ..<24.6: goal = SIMD2(0.85, -0.04); say("Full right stick: one aileron roll.")
            case ..<28: goal = level(); say("Settle. Now a loop: watch the stick come back.")
            case ..<38: goal = SIMD2(0, 0.62); say("Over the top. Grab the stick any time to take over.")
            default: goal = level(); say("Wings level. Grab the stick to fly it yourself.")
            }
            // the target moves smoothly so the stick glides, never snaps
            let d = goal - ghostStick, step = 1.4 * 0.01
            ghostStick = simd_length(d) <= step ? goal : ghostStick + d / simd_length(d) * step
            ghostTarget = ghostStick

        case .dive:
            turbTarget = 0.1 + max(0, (speed - 200) / 300)
            switch t {
            case ..<6: speedTarget = 170; say("Push the nose down. The stick stiffens as speed builds.")
            case ..<28:
                speedTarget = nil; throttle = 1
                if speed > 275 { say("Past the limit: flutter in the stick. Pull out, gently.") }
                else { say("Keep diving. Feel both axes load up with speed.") }
            default:
                speedTarget = 200
                say("Level off and hold the trigger. Feel the guns.")
            }
        }
    }

    /// Stick position that brings the wings level and holds the nose near the horizon.
    private func level() -> SIMD2<Double> {
        SIMD2(max(-0.6, min(0.6, -bank * 0.9)), max(-0.35, min(0.45, -pitch * 1.8 - fwd.y * 0.4 + (1 - up.y) * 0.4)))
    }

    private func holdBank(_ deg: Double, pull: Double) -> SIMD2<Double> {
        let e = deg * .pi / 180 - bank
        return SIMD2(max(-0.6, min(0.6, e * 0.9)), abs(bank) > 0.6 ? pull - pitch : 0.05)
    }

    private func randn() -> Double {
        let u1 = Double.random(in: 1e-9..<1), u2 = Double.random(in: 0..<1)
        return sqrt(-2 * log(u1)) * cos(2 * .pi * u2)
    }

    private func rotate(_ v: V3, _ k: V3, _ a: Double) -> V3 {
        v * cos(a) + simd_cross(k, v) * sin(a) + k * simd_dot(k, v) * (1 - cos(a))
    }
}
