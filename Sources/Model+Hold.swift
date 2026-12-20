import Foundation
import simd

/// Trim's continuous force: the trim hold (the stick rests where the pilot trimmed it) plus whatever the flight
/// demos add, mixed and sent to the base every input sample. Everything here is capped and ramped: nothing
/// arrives as a jolt, and the base's force gate or Stop force silences it at once.
struct HoldState {
    var target = SIMD2<Double>(0, 0)      // where the trim point has glided to so far
    var integral = SIMD2<Double>(0, 0)
    var lastPos = SIMD2<Double>(0, 0)
    var vel = SIMD2<Double>(0, 0)
    var lastTime = 0.0
    var envelope = 0.0                    // 0…1, ramps force in and out
    var streaming = false
    var reversals: [Double] = []          // times the stick's direction flipped at speed
    var lastSign = SIMD2<Double>(0, 0)
    var acc = SIMD2<Double>(0, 0)
    var lastVel = SIMD2<Double>(0, 0)
}

extension AppModel {
    var trimPoint: SIMD2<Double> { SIMD2(feel.centerX, feel.centerY) }
    /// Trim's own trim hold. Off while live MSFS drives the stick: the sim's trim is the one that counts then, and an
    /// old trim point left far off centre would otherwise pin the stick there.
    var isTrimmed: Bool { (abs(feel.centerX) > 0.01 || abs(feel.centerY) > 0.01) && !flight.liveNow }

    func setTrim(x: Double, y: Double) {
        // up to full deflection: with usable travel measured, 1 is the base's wall (Model+Travel)
        feel.centerX = max(-1, min(1, x))
        feel.centerY = max(-1, min(1, y))
    }

    /// Called from the input loop (~120 Hz).
    func tickForce(now: Double) {
        var h = hold
        let dt = h.lastTime == 0 ? 1.0 / 120 : min(0.05, now - h.lastTime)
        h.lastTime = now
        let pos = SIMD2(state.normalized(0), state.normalized(1))
        h.vel = h.vel * 0.8 + (pos - h.lastPos) / max(dt, 0.001) * 0.2
        h.lastPos = pos

        // shake guard: a stick swinging back and forth fast, many times a second, means a force loop is
        // fighting itself. Cut everything at once and hold off for a moment.
        for axis in 0..<2 {
            let v = h.vel[axis]
            guard abs(v) > 2.0 else { continue }
            let s: Double = v > 0 ? 1 : -1
            if h.lastSign[axis] != 0 && s != h.lastSign[axis] { h.reversals.append(now) }
            h.lastSign[axis] = s
        }
        h.reversals.removeAll { now - $0 > 1.0 }
        if h.reversals.count >= 8 {
            h.reversals = []
            h.envelope = 0
            shakeGuardUntil = now + 2
        }

        // DCS's own force feedback, when the PC relays it (docs/dcs-contract.md §2). Like live MSFS, it switches
        // Trim effects on by itself; Stop force still wins.
        if !forceOn && !forceHalted && connected && dcsForce.active { setForce(true) }
        h.acc = h.acc * 0.85 + (h.vel - h.lastVel) / max(dt, 0.001) * 0.15
        h.lastVel = h.vel
        let dcs = (forceOn && !forceHalted) ? dcsForce.force(now: now, pos: pos, vel: h.vel, acc: h.acc) : nil
        if forceHalted { dcsForce.clear() }
        var sim = simForce
        if let dcs { sim = (sim ?? .zero) + dcs }
        let active = forceOn && !forceHalted && connected && (isTrimmed || sim != nil) && now >= shakeGuardUntil
        h.envelope = active ? min(1, h.envelope + dt / 0.8) : max(0, h.envelope - dt / 0.25)

        // the trim point glides, so a big drag on the pad never yanks the stick
        let goal = isTrimmed ? trimPoint : SIMD2<Double>(0, 0)
        let d = goal - h.target, step = 1.4 * dt
        h.target = length(d) <= step ? goal : h.target + d / length(d) * step

        // The hold is in the base's own torque units (not scaled by the Trim effects slider): it has to beat the
        // base's centring spring to reach the trim point, and at a low effects strength it never could (2026-12-20:
        // a clicked point far out was never reached). Capped at 0.6 of the base's torque.
        var hf = SIMD2<Double>(0, 0)
        if isTrimmed || length(h.target) > 0.01 {
            let err = h.target - pos
            // a spring centred on the trim point, plus a feed-forward and an integral that learn the push which
            // cancels the base's own centring spring. The integral only freezes when the stick is far from where it
            // should be (the pilot is holding it away on purpose), so it can't wind up against a hand.
            if length(err) < 0.6 { h.integral += err * dt * 1.6 }
            h.integral = simd_clamp(h.integral, SIMD2(repeating: -0.45), SIMD2(repeating: 0.45))
            hf = h.target * 0.3 + err * 0.75 + h.integral - h.vel * 0.12
            hf = simd_clamp(hf, SIMD2(repeating: -0.6), SIMD2(repeating: 0.6))
        } else {
            h.integral *= 0.9
        }
        var f = simd_clamp(sim ?? SIMD2<Double>(0, 0), SIMD2(repeating: -0.9), SIMD2(repeating: 0.9))
        f *= h.envelope
        hf *= h.envelope

        recordTick(now: now, dt: dt, pos: pos, sim: simForce, dcs: dcs, out: f, hold: hf, envelope: h.envelope)
        if h.envelope > 0 {
            ffb.stream(x: f.x, y: f.y, holdX: hf.x, holdY: hf.y)
            h.streaming = true
        } else if h.streaming {
            ffb.endStream()
            h.streaming = false
        }
        forceNow = f + hf
        hold = h
    }
}
