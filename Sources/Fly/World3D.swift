import SceneKit
import SwiftUI
import simd

// The 3D world behind the HUD: dusk sky, patchwork fields, cumulus, far ridges, the jet and the drones.
// The sim writes a snapshot at 100 Hz; SceneKit's render thread reads it and moves the nodes. Sim
// coordinates are left-handed (right = up × forward); SceneKit is right-handed, so x is mirrored here.

struct BanditSnap: Sendable {
    var id: Int
    var pos: V3, fwd: V3, up: V3
    var burning: Bool
    var alive: Bool
}

struct SceneSnap: Sendable {
    var camPos = V3(0, 600, -30), camFwd = V3(0, 0, 1), camUp = V3(0, 1, 0)
    var pos = V3(0, 600, 0), fwd = V3(0, 0, 1), up = V3(0, 1, 0)
    var throttle = 0.5
    var chase = false
    var bandits: [BanditSnap] = []
    var storm: [V3] = []
    var stormLevel = 0.0
    var explosions = 0
    var lastExplosion = V3(0, 0, 0)
    var missiles: [(Int, V3, V3)] = []
    var afterburner = false
    var vapor = false
    var stick = SIMD2<Double>(0, 0)
    var twist = 0.0
}

final class SceneBox: @unchecked Sendable {
    private let lock = NSLock()
    private var snap = SceneSnap()
    func write(_ s: SceneSnap) { lock.lock(); snap = s; lock.unlock() }
    func read() -> SceneSnap { lock.lock(); defer { lock.unlock() }; return snap }
}

@inline(__always) private func scn(_ v: V3) -> SIMD3<Float> { SIMD3(Float(-v.x), Float(v.y), Float(v.z)) }

/// A rotation whose local X, Y, −Z are the given right, up and forward (in sim coordinates).
private func orientation(fwd: V3, up: V3) -> simd_quatf {
    let f = simd_normalize(scn(fwd)), u0 = simd_normalize(scn(up))
    let r = simd_normalize(simd_cross(u0, -f))
    let u = simd_cross(-f, r)
    return simd_quatf(simd_float3x3(columns: (r, u, -f)))
}

struct World3D: NSViewRepresentable {
    let box: SceneBox

    func makeCoordinator() -> WorldScene { WorldScene(box: box) }

    func makeNSView(context: Context) -> SCNView {
        let v = SCNView(frame: .zero)
        v.scene = context.coordinator.scene
        v.pointOfView = context.coordinator.camera
        v.delegate = context.coordinator
        v.rendersContinuously = true
        v.preferredFramesPerSecond = 60
        v.antialiasingMode = .multisampling4X
        v.backgroundColor = .black
        v.allowsCameraControl = false
        return v
    }

    func updateNSView(_ v: SCNView, context: Context) {}
}

final class WorldScene: NSObject, SCNSceneRendererDelegate, @unchecked Sendable {
    let scene = SCNScene()
    let camera = SCNNode()
    private let box: SceneBox
    private let ground = SCNNode()
    private let ridges = SCNNode()
    private let cumulus = SCNNode()
    private var stormPuffs: [SCNNode] = []
    private let jet: SCNNode
    private let burner: SCNNode
    private var surfaces: [(SCNNode, String, Double)] = []   // hinge, which control, sign
    private var bandits: [Int: SCNNode] = [:]
    private var smoking: Set<Int> = []
    private var explosionsSeen = 0
    private var missileNodes: [Int: SCNNode] = [:]
    private var vapor: [SCNParticleSystem] = []
    private let blob = World3D.blobImage()

    static let haze = NSColor(srgbRed: 0.60, green: 0.55, blue: 0.52, alpha: 1)

    init(box: SceneBox) {
        self.box = box
        (jet, burner) = WorldScene.makeJet(livery: NSColor(srgbRed: 0.56, green: 0.59, blue: 0.62, alpha: 1), burner: true)
        super.init()
        addControlSurfaces()
        build()
    }

    // MARK: - building

    private func build() {
        scene.background.contents = World3D.skyImage()
        scene.fogStartDistance = 2500
        scene.fogEndDistance = 26_000
        scene.fogDensityExponent = 1.4
        scene.fogColor = WorldScene.haze

        let cam = SCNCamera()
        cam.fieldOfView = CGFloat(2 * atan(0.5 / 0.95) * 180 / .pi)
        cam.projectionDirection = .vertical
        cam.zNear = 1
        cam.zFar = 60_000
        cam.wantsHDR = true
        cam.bloomIntensity = 0.35
        cam.bloomThreshold = 0.9
        camera.camera = cam
        scene.rootNode.addChildNode(camera)

        let sun = SCNNode()
        sun.light = SCNLight()
        sun.light!.type = .directional
        sun.light!.color = NSColor(srgbRed: 1.0, green: 0.86, blue: 0.7, alpha: 1)
        sun.light!.intensity = 1700
        sun.eulerAngles = SCNVector3(-0.42, 0.9, 0)
        scene.rootNode.addChildNode(sun)
        let sky = SCNNode()
        sky.light = SCNLight()
        sky.light!.type = .ambient
        sky.light!.color = NSColor(srgbRed: 0.55, green: 0.6, blue: 0.72, alpha: 1)
        sky.light!.intensity = 520
        scene.rootNode.addChildNode(sky)

        // ground: a 48 km patchwork that follows the aircraft in whole tiles
        let plane = SCNPlane(width: 48_000, height: 48_000)
        let m = SCNMaterial()
        m.diffuse.contents = World3D.fieldsImage()
        m.diffuse.wrapS = .repeat; m.diffuse.wrapT = .repeat
        m.diffuse.contentsTransform = SCNMatrix4MakeScale(24, 24, 1)
        m.diffuse.mipFilter = .linear
        m.diffuse.maxAnisotropy = 16
        m.lightingModel = .lambert
        plane.materials = [m]
        ground.geometry = plane
        ground.eulerAngles.x = -.pi / 2
        scene.rootNode.addChildNode(ground)

        // far ridges, hazed by the fog
        let rock = SCNMaterial()
        rock.diffuse.contents = NSColor(srgbRed: 0.33, green: 0.34, blue: 0.38, alpha: 1)
        rock.lightingModel = .lambert
        var r = SeededRandom(seed: 7)
        for i in 0..<36 {
            let a = Double(i) / 36 * 2 * .pi + r.next() * 0.1
            let h = 900 + r.next() * 1900, w = 3500 + r.next() * 4000
            let p = SCNPyramid(width: w, height: h, length: w * (0.6 + r.next() * 0.6))
            p.materials = [rock]
            let n = SCNNode(geometry: p)
            let d = 19_000 + r.next() * 3000
            n.position = SCNVector3(sin(a) * d, -50, cos(a) * d)
            n.eulerAngles.y = r.next() * .pi
            ridges.addChildNode(n)
        }
        scene.rootNode.addChildNode(ridges)

        // fair-weather cumulus
        var c = SeededRandom(seed: 42)
        for _ in 0..<46 {
            let cloud = SCNNode()
            let base = V3((c.next() - 0.5) * 30_000, 900 + c.next() * 500, (c.next() - 0.5) * 30_000)
            for k in 0..<9 {
                let size = 260 + c.next() * 420
                let p = SCNPlane(width: size * 1.6, height: size)
                p.materials = [cloudMaterial(shade: 0.86 + c.next() * 0.14 - (k < 3 ? 0.12 : 0))]
                let n = SCNNode(geometry: p)
                n.position = SCNVector3(scn(base + V3((c.next() - 0.5) * 900, c.next() * 320, (c.next() - 0.5) * 900)))
                n.constraints = [SCNBillboardConstraint()]
                cloud.addChildNode(n)
            }
            cumulus.addChildNode(cloud)
        }
        scene.rootNode.addChildNode(cumulus)

        // storm cloud pool
        for _ in 0..<60 {
            let p = SCNPlane(width: 1100, height: 650)
            p.materials = [cloudMaterial(shade: 0.32)]
            let n = SCNNode(geometry: p)
            n.constraints = [SCNBillboardConstraint()]
            n.isHidden = true
            stormPuffs.append(n)
            scene.rootNode.addChildNode(n)
        }

        scene.rootNode.addChildNode(jet)
        // wingtip vapour, shown when pulling hard
        for side in [-1.0, 1.0] {
            let tip = SCNNode()
            tip.position = SCNVector3(side * 5.5, -0.25, 2.6)
            let p = SCNParticleSystem()
            p.particleImage = blob
            p.birthRate = 0
            p.particleLifeSpan = 0.9
            p.particleSize = 0.7
            p.particleColor = NSColor(white: 1, alpha: 0.55)
            p.blendMode = .alpha
            p.particleVelocity = 0
            let fade = SCNParticlePropertyController(animation: {
                let a = CAKeyframeAnimation(); a.values = [0.8, 0.0]; a.keyTimes = [0, 1]; return a
            }())
            p.propertyControllers = [.opacity: fade]
            tip.addParticleSystem(p)
            vapor.append(p)
            jet.addChildNode(tip)
        }
    }

    /// Ailerons, all-moving tailplanes and a rudder on the player's jet, hinged so they follow the stick.
    private func addControlSurfaces() {
        let m = SCNMaterial(); m.lightingModel = .physicallyBased
        m.diffuse.contents = NSColor(srgbRed: 0.50, green: 0.53, blue: 0.56, alpha: 1)
        m.roughness.contents = 0.5; m.metalness.contents = 0.45
        func hinge(_ at: SCNVector3, _ box: SCNBox, offset: SCNVector3, _ which: String, _ sign: Double) {
            box.materials = [m]
            let h = SCNNode(); h.position = at
            let n = SCNNode(geometry: box); n.position = offset
            h.addChildNode(n)
            jet.addChildNode(h)
            surfaces.append((h, which, sign))
        }
        for side in [-1.0, 1.0] {
            // aileron along the outer trailing edge
            hinge(SCNVector3(side * 3.9, -0.2, 3.05), SCNBox(width: 2.6, height: 0.1, length: 0.75, chamferRadius: 0.03),
                  offset: SCNVector3(0, 0, 0.37), "aileron", side)
            // all-moving tailplane, pivoting near its middle
            hinge(SCNVector3(side * 1.6, 0.08, 6.1), SCNBox(width: 2.4, height: 0.09, length: 1.6, chamferRadius: 0.03),
                  offset: SCNVector3(0, 0, 0.3), "elevator", 1)
        }
        hinge(SCNVector3(0, 2.45, 7.35), SCNBox(width: 0.12, height: 2.6, length: 0.85, chamferRadius: 0.03),
              offset: SCNVector3(0, 0, 0.42), "rudder", 1)
    }

    private func makeMissile() -> SCNNode {
        let root = SCNNode()
        let body = SCNCylinder(radius: 0.13, height: 2.9)
        let m = SCNMaterial(); m.lightingModel = .physicallyBased
        m.diffuse.contents = NSColor(white: 0.9, alpha: 1); m.roughness.contents = 0.5
        body.materials = [m]
        let b = SCNNode(geometry: body); b.eulerAngles.x = .pi / 2
        root.addChildNode(b)
        let flame = SCNSphere(radius: 0.35)
        let fm = SCNMaterial(); fm.lightingModel = .constant
        fm.emission.contents = NSColor(srgbRed: 1, green: 0.8, blue: 0.5, alpha: 1)
        fm.diffuse.contents = NSColor(srgbRed: 1, green: 0.8, blue: 0.5, alpha: 1)
        flame.materials = [fm]
        let f = SCNNode(geometry: flame); f.position = SCNVector3(0, 0, 1.7)
        root.addChildNode(f)
        let trail = SCNParticleSystem()
        trail.particleImage = blob
        trail.birthRate = 140
        trail.particleLifeSpan = 2.6
        trail.particleSize = 1.4
        trail.particleColor = NSColor(white: 0.92, alpha: 0.7)
        trail.particleVelocity = 2
        trail.spreadingAngle = 25
        trail.blendMode = .alpha
        let grow = SCNParticlePropertyController(animation: {
            let a = CAKeyframeAnimation(); a.values = [1.0, 5.0]; a.keyTimes = [0, 1]; return a
        }())
        let fade = SCNParticlePropertyController(animation: {
            let a = CAKeyframeAnimation(); a.values = [0.8, 0.0]; a.keyTimes = [0, 1]; return a
        }())
        trail.propertyControllers = [.size: grow, .opacity: fade]
        f.addParticleSystem(trail)
        return root
    }

    private func cloudMaterial(shade: Double) -> SCNMaterial {
        let m = SCNMaterial()
        m.diffuse.contents = blob
        m.multiply.contents = NSColor(white: shade, alpha: 1)
        m.lightingModel = .constant
        m.isDoubleSided = true
        m.writesToDepthBuffer = false
        m.blendMode = .alpha
        return m
    }

    // MARK: - every frame

    func renderer(_ renderer: any SCNSceneRenderer, updateAtTime time: TimeInterval) {
        let s = box.read()
        SCNTransaction.begin()
        SCNTransaction.disableActions = true

        camera.simdPosition = scn(s.camPos)
        camera.simdOrientation = orientation(fwd: s.camFwd, up: s.camUp)

        // scenery that follows in whole tiles, so it never visibly slides
        let tile = 2000.0
        ground.simdPosition = SIMD3(Float(-(s.pos.x / tile).rounded() * tile), 0, Float((s.pos.z / tile).rounded() * tile))
        ridges.simdPosition = SIMD3(Float(-s.pos.x), 0, Float(s.pos.z))
        let span = 30_000.0
        cumulus.simdPosition = SIMD3(Float(-(s.pos.x / span).rounded() * span), 0, Float((s.pos.z / span).rounded() * span))

        jet.isHidden = !s.chase
        jet.simdPosition = scn(s.pos)
        jet.simdOrientation = orientation(fwd: s.fwd, up: s.up)
        burner.simdScale = s.afterburner ? SIMD3(1.35, 1.35, 3.0) : SIMD3(1, 1, Float(0.4 + s.throttle * 1.6))
        burner.opacity = s.afterburner ? 1 : CGFloat(0.25 + s.throttle * 0.75)
        for p in vapor { p.birthRate = s.vapor && s.chase ? 160 : 0 }
        for (h, which, sign) in surfaces {
            switch which {
            case "aileron": h.eulerAngles.x = CGFloat(-sign * s.stick.x * 0.38)   // right stick: right aileron up
            case "elevator": h.eulerAngles.x = CGFloat(-s.stick.y * 0.3)          // pull: trailing edges up
            default: h.eulerAngles.y = CGFloat(s.twist * 0.4)
            }
        }

        var liveMissiles = Set<Int>()
        for (id, p, dir) in s.missiles {
            liveMissiles.insert(id)
            let n = missileNodes[id] ?? {
                let m = makeMissile()
                scene.rootNode.addChildNode(m)
                missileNodes[id] = m
                return m
            }()
            n.simdPosition = scn(p)
            n.simdOrientation = orientation(fwd: dir, up: abs(dir.y) > 0.95 ? V3(1, 0, 0) : V3(0, 1, 0))
        }
        for (id, n) in missileNodes where !liveMissiles.contains(id) { n.removeFromParentNode(); missileNodes[id] = nil }

        for (i, n) in stormPuffs.enumerated() {
            if i < s.storm.count {
                n.isHidden = false
                n.simdPosition = scn(s.storm[i])
                n.opacity = CGFloat(min(0.95, 0.35 + s.stormLevel))
            } else { n.isHidden = true }
        }

        var seen = Set<Int>()
        for b in s.bandits {
            seen.insert(b.id)
            let n = bandits[b.id] ?? {
                let (j, _) = WorldScene.makeJet(livery: NSColor(srgbRed: 0.36, green: 0.38, blue: 0.36, alpha: 1), burner: true)
                scene.rootNode.addChildNode(j)
                bandits[b.id] = j
                return j
            }()
            n.isHidden = !b.alive
            n.simdPosition = scn(b.pos)
            n.simdOrientation = orientation(fwd: b.fwd, up: b.up)
            if b.burning && !smoking.contains(b.id) {
                smoking.insert(b.id)
                n.addParticleSystem(smoke())
            } else if !b.burning && smoking.contains(b.id) {
                smoking.remove(b.id)
                n.removeAllParticleSystems()
            }
        }
        for (id, n) in bandits where !seen.contains(id) { n.removeFromParentNode(); bandits[id] = nil; smoking.remove(id) }

        if s.explosions != explosionsSeen {
            explosionsSeen = s.explosions
            var t = SCNMatrix4Identity
            let p = scn(s.lastExplosion)
            t = SCNMatrix4MakeTranslation(CGFloat(p.x), CGFloat(p.y), CGFloat(p.z))
            scene.addParticleSystem(explosion(), transform: t)
        }
        SCNTransaction.commit()
    }

    // MARK: - effects

    private func smoke() -> SCNParticleSystem {
        let p = SCNParticleSystem()
        p.particleImage = blob
        p.birthRate = 70
        p.particleLifeSpan = 3.5
        p.particleSize = 5
        p.particleSizeVariation = 2
        p.particleColor = NSColor(white: 0.12, alpha: 0.8)
        p.particleVelocity = 4
        p.spreadingAngle = 30
        p.blendMode = .alpha
        p.isAffectedByGravity = false
        p.particleColorVariation = SCNVector4(0, 0, 0.1, 0)
        let grow = SCNParticlePropertyController(animation: {
            let a = CAKeyframeAnimation(); a.values = [1.0, 6.0]; a.keyTimes = [0, 1]; return a
        }())
        p.propertyControllers = [.size: grow]
        return p
    }

    private func explosion() -> SCNParticleSystem {
        let p = SCNParticleSystem()
        p.particleImage = blob
        p.birthRate = 2500
        p.emissionDuration = 0.08
        p.loops = false
        p.particleLifeSpan = 1.6
        p.particleLifeSpanVariation = 0.6
        p.particleSize = 14
        p.particleSizeVariation = 8
        p.particleVelocity = 70
        p.particleVelocityVariation = 40
        p.spreadingAngle = 180
        p.blendMode = .additive
        p.particleColor = NSColor(srgbRed: 1, green: 0.62, blue: 0.25, alpha: 1)
        let fade = SCNParticlePropertyController(animation: {
            let a = CAKeyframeAnimation(); a.values = [1.0, 0.0]; a.keyTimes = [0, 1]; return a
        }())
        p.propertyControllers = [.opacity: fade]
        return p
    }

    // MARK: - the jet

    /// A small two-seat-trainer-sized jet, nose toward −Z, about 15 m long.
    static func makeJet(livery: NSColor, burner withBurner: Bool) -> (SCNNode, SCNNode) {
        let root = SCNNode()
        func metal(_ c: NSColor, rough: CGFloat = 0.55, metal: CGFloat = 0.45) -> SCNMaterial {
            let m = SCNMaterial(); m.lightingModel = .physicallyBased
            m.diffuse.contents = c; m.roughness.contents = rough; m.metalness.contents = metal
            return m
        }
        let skin = metal(livery)
        let dark = metal(NSColor(white: 0.16, alpha: 1), rough: 0.4, metal: 0.7)

        let body = SCNCapsule(capRadius: 0.95, height: 13)
        body.materials = [skin]
        let bodyN = SCNNode(geometry: body)
        bodyN.eulerAngles.x = .pi / 2
        bodyN.scale = SCNVector3(1, 1, 0.82)
        root.addChildNode(bodyN)

        let nose = SCNCone(topRadius: 0, bottomRadius: 0.78, height: 3.2)
        nose.materials = [skin]
        let noseN = SCNNode(geometry: nose)
        noseN.eulerAngles.x = -.pi / 2
        noseN.position = SCNVector3(0, -0.05, -7.6)
        root.addChildNode(noseN)

        let glass = SCNMaterial(); glass.lightingModel = .physicallyBased
        glass.diffuse.contents = NSColor(srgbRed: 0.08, green: 0.12, blue: 0.16, alpha: 1)
        glass.roughness.contents = 0.08; glass.metalness.contents = 0.9
        let canopy = SCNSphere(radius: 0.75)
        canopy.materials = [glass]
        let canopyN = SCNNode(geometry: canopy)
        canopyN.scale = SCNVector3(0.85, 0.75, 2.6)
        canopyN.position = SCNVector3(0, 0.72, -3.4)
        root.addChildNode(canopyN)

        func slab(_ pts: [CGPoint], thick: CGFloat, mat: SCNMaterial) -> SCNNode {
            let path = NSBezierPath()
            path.move(to: pts[0]); for p in pts.dropFirst() { path.line(to: p) }; path.close()
            let s = SCNShape(path: path, extrusionDepth: thick)
            s.materials = [mat]
            return SCNNode(geometry: s)
        }
        // wings: x = span, y = forward
        for side in [-1.0, 1.0] {
            let w = slab([CGPoint(x: 0, y: 2.2), CGPoint(x: side * 5.6, y: -1.6), CGPoint(x: side * 5.6, y: -2.6), CGPoint(x: 0, y: -3.0)], thick: 0.22, mat: skin)
            w.eulerAngles.x = -.pi / 2
            w.position = SCNVector3(0, -0.25, 0.6)
            root.addChildNode(w)
            let h = slab([CGPoint(x: 0, y: 1.0), CGPoint(x: side * 2.6, y: -0.6), CGPoint(x: side * 2.6, y: -1.3), CGPoint(x: 0, y: -1.4)], thick: 0.16, mat: skin)
            h.eulerAngles.x = -.pi / 2
            h.position = SCNVector3(0, 0.05, 6.0)
            root.addChildNode(h)
            let intake = SCNBox(width: 0.6, height: 0.8, length: 3.2, chamferRadius: 0.15)
            intake.materials = [skin]
            let iN = SCNNode(geometry: intake)
            iN.position = SCNVector3(side * 1.05, -0.1, -1.0)
            root.addChildNode(iN)
        }
        // fin: x = forward, y = up
        let fin = slab([CGPoint(x: 1.6, y: 0), CGPoint(x: -1.2, y: 3.4), CGPoint(x: -2.4, y: 3.4), CGPoint(x: -2.4, y: 0)], thick: 0.18, mat: skin)
        fin.eulerAngles.y = .pi / 2
        fin.position = SCNVector3(0, 0.6, 5.2)
        root.addChildNode(fin)

        let nozzle = SCNTube(innerRadius: 0.5, outerRadius: 0.72, height: 1.2)
        nozzle.materials = [dark]
        let nozzleN = SCNNode(geometry: nozzle)
        nozzleN.eulerAngles.x = .pi / 2
        nozzleN.position = SCNVector3(0, 0, 7.2)
        root.addChildNode(nozzleN)

        let flame = SCNCone(topRadius: 0.05, bottomRadius: 0.5, height: 3.4)
        let fm = SCNMaterial()
        fm.lightingModel = .constant
        fm.diffuse.contents = NSColor(srgbRed: 1, green: 0.55, blue: 0.2, alpha: 1)
        fm.emission.contents = NSColor(srgbRed: 1, green: 0.6, blue: 0.25, alpha: 1)
        fm.blendMode = .add
        fm.writesToDepthBuffer = false
        flame.materials = [fm]
        let flameN = SCNNode(geometry: flame)
        flameN.eulerAngles.x = .pi / 2
        flameN.position = SCNVector3(0, 0, 1.7)
        let burnerN = SCNNode()
        burnerN.position = SCNVector3(0, 0, 7.8)
        burnerN.addChildNode(flameN)
        burnerN.isHidden = !withBurner
        root.addChildNode(burnerN)
        return (root, burnerN)
    }
}


// MARK: - procedural textures

extension World3D {
    /// A dusk sky as an equirectangular map: deep blue overhead, warm haze at the horizon, dim below.
    static func skyImage() -> NSImage {
        let w = 512, h = 256
        return NSImage(size: NSSize(width: w, height: h), flipped: false) { r in
            let g = NSGradient(colorsAndLocations:
                (NSColor(srgbRed: 0.30, green: 0.27, blue: 0.27, alpha: 1), 0.0),
                (WorldScene.haze, 0.49),
                (NSColor(srgbRed: 0.86, green: 0.66, blue: 0.48, alpha: 1), 0.505),
                (NSColor(srgbRed: 0.52, green: 0.56, blue: 0.64, alpha: 1), 0.6),
                (NSColor(srgbRed: 0.22, green: 0.30, blue: 0.44, alpha: 1), 0.8),
                (NSColor(srgbRed: 0.10, green: 0.14, blue: 0.24, alpha: 1), 1.0))!
            g.draw(in: r, angle: 90)
            return true
        }
    }

    /// One 2 km tile of farmland: fields in muted greens and browns, hedges, a road, a dark wood.
    static func fieldsImage() -> NSImage {
        let n = 1024
        return NSImage(size: NSSize(width: n, height: n), flipped: false) { r in
            var rng = SeededRandom(seed: 1234)
            let palette: [NSColor] = [
                NSColor(srgbRed: 0.30, green: 0.36, blue: 0.20, alpha: 1), NSColor(srgbRed: 0.38, green: 0.40, blue: 0.22, alpha: 1),
                NSColor(srgbRed: 0.44, green: 0.40, blue: 0.27, alpha: 1), NSColor(srgbRed: 0.26, green: 0.32, blue: 0.20, alpha: 1),
                NSColor(srgbRed: 0.50, green: 0.45, blue: 0.31, alpha: 1), NSColor(srgbRed: 0.34, green: 0.39, blue: 0.25, alpha: 1)]
            palette[0].setFill(); r.fill()
            var y = 0.0
            while y < Double(n) {
                let rowH = 40 + rng.next() * 110
                var x = 0.0
                while x < Double(n) {
                    let w = 50 + rng.next() * 160
                    palette[Int(rng.next() * Double(palette.count)) % palette.count].setFill()
                    NSRect(x: x, y: y, width: w - 2, height: rowH - 2).fill()
                    x += w
                }
                y += rowH
            }
            // woods
            NSColor(srgbRed: 0.16, green: 0.22, blue: 0.14, alpha: 1).setFill()
            for _ in 0..<14 {
                let s = 30 + rng.next() * 90
                NSBezierPath(ovalIn: NSRect(x: rng.next() * Double(n), y: rng.next() * Double(n), width: s * 1.5, height: s)).fill()
            }
            // a road and a river
            NSColor(srgbRed: 0.62, green: 0.60, blue: 0.55, alpha: 1).setStroke()
            let road = NSBezierPath(); road.lineWidth = 3
            road.move(to: NSPoint(x: 0, y: 300)); road.curve(to: NSPoint(x: Double(n), y: 700), controlPoint1: NSPoint(x: 400, y: 200), controlPoint2: NSPoint(x: 600, y: 900))
            road.stroke()
            NSColor(srgbRed: 0.27, green: 0.36, blue: 0.42, alpha: 1).setStroke()
            let river = NSBezierPath(); river.lineWidth = 6
            river.move(to: NSPoint(x: 700, y: 0)); river.curve(to: NSPoint(x: 200, y: Double(n)), controlPoint1: NSPoint(x: 900, y: 400), controlPoint2: NSPoint(x: 100, y: 600))
            river.stroke()
            return true
        }
    }

    /// A soft round puff for clouds and smoke.
    static func blobImage() -> NSImage {
        NSImage(size: NSSize(width: 128, height: 128), flipped: false) { r in
            // a long, soft falloff so close-up puffs never show an edge
            let g = NSGradient(colorsAndLocations: (NSColor(white: 1, alpha: 0.9), 0), (NSColor(white: 1, alpha: 0.6), 0.3),
                               (NSColor(white: 1, alpha: 0.25), 0.6), (NSColor(white: 1, alpha: 0.07), 0.85), (NSColor(white: 1, alpha: 0), 1))!
            g.draw(in: NSBezierPath(ovalIn: r), relativeCenterPosition: .zero)
            return true
        }
    }
}
