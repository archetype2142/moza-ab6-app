import Foundation
import simd
import TrimCore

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
    // trim-feel's MSFS effects, set by the profile (0 = off): trim follow (pitch, roll), elevator droop, stick shaker,
    // brake shudder, nosewheel shimmy, rate damping
    var trimPitch = 0.0, trimRoll = 0.0, droop = 0.0, shaker = 0.0, brakes = 0.0, shimmy = 0.0, rateDamping = 0.0
    // and the shaker's AoA and rate, buffet onset and stall AoA, rotor, prop diameter, transonic buffet, DCS weapons
    var shakerAoa = 0.0, shakerHz = 0.0, onsetAoa = 0.0, stallAoa = 0.0, rotor = 0.0, propDiameter = 0.0
    var transonic = 0.0, transonicMach = 0.0, weapons = 0.0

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
        trimPitch = try c.decodeIfPresent(Double.self, forKey: .trimPitch) ?? d.trimPitch
        trimRoll = try c.decodeIfPresent(Double.self, forKey: .trimRoll) ?? d.trimRoll
        droop = try c.decodeIfPresent(Double.self, forKey: .droop) ?? d.droop
        shaker = try c.decodeIfPresent(Double.self, forKey: .shaker) ?? d.shaker
        brakes = try c.decodeIfPresent(Double.self, forKey: .brakes) ?? d.brakes
        shimmy = try c.decodeIfPresent(Double.self, forKey: .shimmy) ?? d.shimmy
        rateDamping = try c.decodeIfPresent(Double.self, forKey: .rateDamping) ?? d.rateDamping
        shakerAoa = try c.decodeIfPresent(Double.self, forKey: .shakerAoa) ?? d.shakerAoa
        shakerHz = try c.decodeIfPresent(Double.self, forKey: .shakerHz) ?? d.shakerHz
        onsetAoa = try c.decodeIfPresent(Double.self, forKey: .onsetAoa) ?? d.onsetAoa
        stallAoa = try c.decodeIfPresent(Double.self, forKey: .stallAoa) ?? d.stallAoa
        rotor = try c.decodeIfPresent(Double.self, forKey: .rotor) ?? d.rotor
        propDiameter = try c.decodeIfPresent(Double.self, forKey: .propDiameter) ?? d.propDiameter
        transonic = try c.decodeIfPresent(Double.self, forKey: .transonic) ?? d.transonic
        transonicMach = try c.decodeIfPresent(Double.self, forKey: .transonicMach) ?? d.transonicMach
        weapons = try c.decodeIfPresent(Double.self, forKey: .weapons) ?? d.weapons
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
    @ObservationIgnored private var liveAltFt = 0.0
    /// A page showing the flight (Fly, MSFS) is on screen.
    @ObservationIgnored private var viewers = 0
    private var viewing: Bool { viewers > 0 }
    /// Live MSFS is driving the aircraft and the forces right now (trim-core decides).
    var liveNow: Bool { model?.liveNow ?? false }
    /// Why live force is held off, for the MSFS page (nil when it isn't).
    var liveNote: String? { model?.feelStatus.liveNote }
    /// The sim's autopilot is moving the stick right now.
    var apFlying: Bool { model?.apFlying ?? false }
    @ObservationIgnored private var demoSent = false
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
    @ObservationIgnored private var ghostOn = false
    @ObservationIgnored private var lightningAt: [Double] = []
    @ObservationIgnored private var publishAt = 0.0
    @ObservationIgnored private var stallSeen = false
    @ObservationIgnored private var noteUntil = 0.0
    @ObservationIgnored private let audio = FlightAudio()
    @ObservationIgnored private var thunder = 0
    /// The demo's sound. Kept in trim-core's settings (`fly_sound`); the bridge copies it in.
    var soundOn = true {
        didSet { if soundOn != oldValue, !syncingSound { model?.bridge.send(.setFlag(flag: .flySound, on: soundOn)) } }
    }
    @ObservationIgnored private var syncingSound = false
    /// The core's value, from the bridge (doesn't echo back as a command).
    func syncSound(_ on: Bool) {
        guard on != soundOn else { return }
        syncingSound = true
        soundOn = on
        syncingSound = false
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
        ghostStick = stick
        running = true
        direct()
    }

    func stop() {
        running = false
        ghostOn = false
        ghostTarget = nil
        gTarget = nil
        turbTarget = 0
        if demoSent { model?.bridge.send(.demoForce(demo: nil)); demoSent = false }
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

        if running {
            elapsed += dt
            if let len = demo.length, elapsed >= len { finish() } else { direct() }
        }
        if liveNow { follow(dt, model) } else if viewing || running { fly(dt, model) }
        let fs = model.feelStatus
        // the demo's flight goes to trim-core, which makes the force
        if running {
            model.bridge.send(.demoForce(demo: demoState(model)))
            demoSent = true
        } else if demoSent {
            model.bridge.send(.demoForce(demo: nil))
            demoSent = false
        }
        force = running || liveNow ? SIMD2(fs.simForceX, fs.simForceY) : .zero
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
            let pw = model.feelStatus.pitchWeight > 0 ? model.feelStatus.pitchWeight : 1
            let rw = model.feelStatus.rollWeight > 0 ? model.feelStatus.rollWeight : 1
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

    /// Live MSFS: the aircraft on the Fly page follows the sim (attitude, speed, G). The forces are trim-core's.
    private func follow(_ dt: Double, _ model: AppModel) {
        let link = model.simLink
        let fs = model.feelStatus
        guard let d = link.latest, link.fresh else {
            turb += (0 - turb) * min(1, dt * 2)
            stall += (0 - stall) * min(1, dt * 2)
            gust *= exp(-dt / 0.3)
            shakeView = .zero
            updateCamera(dt)
            return
        }
        let k = min(1, dt * 25)   // ~40 ms: smooths the steps between 30-60 Hz packets

        // attitude. MSFS: pitch negative nose up, bank positive left wing down.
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

        // the core's feel numbers drive the view's shake
        stall += (fs.stall - stall) * min(1, dt * 4)
        turb += (fs.turb - turb) * min(1, dt * 4)
        jolt *= exp(-dt / 0.12)
        let rattle = buffetLevel * 4 + turb * 3.5 + max(0, load - 4.5) * 0.7
        shakeView = SIMD2(randn(), randn()) * rattle + jolt * 34
        updateStreaks()
        updateCamera(dt)
    }

    // MARK: - forces

    /// Stall buffet or overspeed flutter, 0…1: the core's while live, the demo model's otherwise.
    var buffetLevel: Double {
        if liveNow { return model?.feelStatus.buffet ?? 0 }
        let onset = max(0, min(1, (aoa - 11) / 5))
        let flutter = max(0, min(1, (speed - 275) / 40))
        return max(onset, stall, flutter)
    }

    /// What the demo is doing, for trim-core's force engine (which turns it into force on the stick).
    private func demoState(_ model: AppModel) -> DemoState {
        let firing = running && weapon == .gun && (model.isInputPressed("trigger.1") || model.isInputPressed("trigger.2"))
        return DemoState(speed: speed, load: load, aoa: aoa, stall: stall, turb: turb,
                         gustX: gust.x * turb, gustY: gust.y * turb, joltX: jolt.x, joltY: jolt.y,
                         afterburner: afterburner, gunsFiring: firing, ghost: ghostOn,
                         ghostTarget: ghostTarget.map { GhostTarget(x: $0.x, y: $0.y) })
    }

    /// A note from trim-core's force engine (the shake guard, a takeover from the ghost pilot).
    func coreNote(_ n: String) {
        if running && n.lowercased().contains("oscillat") {
            stop()
            note("Stopped: the stick started to oscillate, so Trim cut the force. Press Start to try again.")
            return
        }
        // the pilot took the stick from the Hands-off demo (or the autopilot)
        if n.hasPrefix("You have control") { ghostOn = false; ghostTarget = nil }
        guard viewing || running else { return }
        note(n)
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
