// Force feedback through the base's standard USB PID reports (the same path DirectInput games use on
// Windows). Report layouts come from the AB6's own HID descriptor:
//   0x11 Set Effect (22 bytes) · 0x13 Set Condition · 0x15 Set Constant Force · 0x14 Set Periodic
//   0x1A Effect Operation · 0x1B Block Free · 0x1C Device Control · 0x1D Device Gain
//   feature 0x21 Create New Effect · feature 0x22 Block Load (returns the effect's block index)
// Safety: stopAll() is always one call away and runs on quit and on kill signals. Trim never turns the
// actuators off: on this base that would take its own centring spring with it.

import Foundation

enum PIDEffect: UInt8 {
    case constant = 1, ramp, square, sine, triangle, sawUp, sawDown, spring, damper, inertia, friction
}

/// Settings that shape the stick's feel with no game running. 0…1 each.
struct FeelSettings: Codable, Equatable {
    var strength = 0.35   // device gain, the master
    var spring = 0.5      // pull to centre
    var damper = 0.15     // resists speed
    var friction = 0.05   // resists any movement
    var inertia = 0.0     // resists acceleration
    var centerX = 0.0     // -1…1, where the spring pulls to (trim)
    var centerY = 0.0
}

final class ForceFeedback: @unchecked Sendable {
    private let stick: HIDStick
    private let queue = DispatchQueue(label: "Trim force", qos: .userInteractive)
    private var blocks: [PIDEffect: UInt8] = [:]
    private var constantBlock: UInt8?
    private(set) var isEnabled = false
    private var wiped = false
    private(set) var lastError: String?

    init(stick: HIDStick) { self.stick = stick }

    // MARK: - public

    /// Effect strength 0…1, applied to every push Trim sends (the device's own gain stays at 100%: on this
    /// base it also scales the stick's built-in feel, which belongs to the Force page's base settings).
    private var strength = 0.35
    private var rollBlock: UInt8?
    private var pitchBlock: UInt8?

    /// Starts Trim's effect channel. Never turns the motors off and never touches the base's own feel.
    func enable(_ feel: FeelSettings) {
        queue.async { [self] in
            if !isEnabled {
                if !wiped {
                    // once per launch: clear every effect the base still holds. Earlier runs (and crashes) left
                    // effects allocated in its pool, and one of them pushed the stick forward whenever force came on
                    // (2026-12-20). HID PID Device Reset frees them all and re-enables the actuators.
                    resetEffects()
                    wiped = true
                }
                send([0x1C, 3])                 // stop anything a game left running
                send([0x1C, 1])                 // actuators on (they are on at power-up)
                send([0x1D, 255])
                isEnabled = true
            }
            strength = feel.strength
        }
    }

    func update(_ feel: FeelSettings) {
        queue.async { [self] in strength = feel.strength }
    }

    /// Every effect stops at once. The motors stay powered so the base keeps its own centring.
    /// Safe to call from any thread, any number of times.
    func stopAll() {
        queue.sync { [self] in
            send([0x1C, 3])   // stop all effects
            isEnabled = false
            streamRunning = false     // the blocks stay allocated; the next stream restarts them
            sent = (0, 0, 0)
        }
    }

    /// A short push, -1…1 per axis (x: + right, y: + back), scaled by `strength`.
    /// Measured on the AB6 (2026-12-19): a polar constant force only moves roll, and the angle is where
    /// the force comes from (90° pushes the stick left); a constant force enabled on the Y axis alone moves
    /// pitch, positive magnitude pushing it forward. So roll and pitch are two separate effects.
    func pulse(x: Double, y: Double, ms: Int) {
        queue.async { [self] in
            guard isEnabled else { return }
            if abs(x) > 0.001 {
                guard let b = rollBlock ?? create(.constant) else { return }
                rollBlock = b
                setEffect(b, .constant, durationMS: UInt16(ms), direction: x < 0 ? 9000 : 27000, axes: 0b111)
                send([0x15, b] + i16(Int(min(1, abs(x)) * strength * 32767)))
                send([0x1A, b, 1, 1])
            }
            if abs(y) > 0.001 {
                guard let b = pitchBlock ?? create(.constant) else { return }
                pitchBlock = b
                setEffect(b, .constant, durationMS: UInt16(ms), direction: 0, axes: 0b010)
                send([0x15, b] + i16(Int(-max(-1, min(1, y)) * strength * 32767)))
                send([0x1A, b, 1, 1])
            }
        }
    }

    // MARK: - continuous force

    /// Three endless constant forces Trim drives at ~100 Hz for trim hold and the flight demos: roll needs one
    /// per side (the polar direction picks the side; no re-programming an effect while it runs), pitch takes a
    /// signed magnitude. `stream` only records the latest value; the queue sends whatever is newest, so a slow
    /// USB moment never builds a backlog of stale forces.
    private(set) var streamBlocks: (left: UInt8, right: UInt8, pitch: UInt8)?
    /// The last magnitudes sent (left, right, pitch), for the force log.
    var lastSent: (Int, Int, Int) { (sent.l, sent.r, sent.p) }
    private var streamRunning = false
    private var streamStartedAt = Date.distantPast
    /// Counts reports the base refused while streaming, for the Fly page's force readout.
    private(set) var streamFailures = 0
    private(set) var streamSends = 0
    private var sent: (l: Int, r: Int, p: Int) = (0, 0, 0)
    private let pendingLock = NSLock()
    private var pending: (x: Double, y: Double, hx: Double, hy: Double)?
    private var flushQueued = false

    /// x: + pushes right, y: + pushes back (towards the pilot); each −1…1 before strength.
    /// holdX/holdY are added after strength, in the base's own torque units (the trim hold).
    func stream(x: Double, y: Double, holdX: Double = 0, holdY: Double = 0) {
        pendingLock.lock()
        pending = (x, y, holdX, holdY)
        let schedule = !flushQueued
        flushQueued = true
        pendingLock.unlock()
        guard schedule else { return }
        queue.async { [self] in
            pendingLock.lock()
            let v = pending
            flushQueued = false
            pendingLock.unlock()
            guard let v, isEnabled, let b = streamBlocks ?? makeStream() else { return }
            // (re)start after a stop, and refresh well inside the effect's 65 s duration
            if !streamRunning || Date().timeIntervalSince(streamStartedAt) > 25 { restartStream(b) }
            let fx = max(-1, min(1, v.x)) * strength + v.hx, fy = max(-1, min(1, v.y)) * strength + v.hy
            let mag = { (f: Double) in Int(max(-1, min(1, f)) * 32767) }
            let l = fx < 0 ? mag(-fx) : 0, r = fx > 0 ? mag(fx) : 0, p = -mag(fy)
            if l != sent.l { streamSend([0x15, b.left] + i16(l)) }
            if r != sent.r { streamSend([0x15, b.right] + i16(r)) }
            if p != sent.p { streamSend([0x15, b.pitch] + i16(p)) }
            sent = (l, r, p)
        }
    }

    /// Zero and stop the continuous forces (they are made again on the next `stream`).
    func endStream() {
        queue.async { [self] in
            guard let b = streamBlocks else { return }
            for blk in [b.left, b.right, b.pitch] { send([0x15, blk] + i16(0)); send([0x1A, blk, 3, 0]) }
            sent = (0, 0, 0)
            streamRunning = false   // keep the blocks: freeing and re-making them can run the base's pool dry
        }
    }

    /// Makes the three stream effects. If the base refuses (its pool full of leftovers, or still busy after a
    /// reset), it frees what it got, resets the base's effects and tries once more; failing that, it waits 3 s
    /// before trying again rather than asking ~100 times a second. On 2026-12-20 a whole flight went by with no
    /// force at all: every request was refused and nothing ever recovered.
    private var streamRetryAt = Date.distantPast
    private func makeStream() -> (left: UInt8, right: UInt8, pitch: UInt8)? {
        guard Date() >= streamRetryAt else { return nil }
        if let s = tryMakeStream() { return s }
        resetEffects()
        if let s = tryMakeStream() { lastError = nil; return s }
        streamRetryAt = Date().addingTimeInterval(3)
        return nil
    }

    private func tryMakeStream() -> (left: UInt8, right: UInt8, pitch: UInt8)? {
        var made: [UInt8] = []
        for _ in 0..<3 {
            guard let b = create(.constant) else {
                for m in made { send([0x1B, m]) }   // Block Free: don't leave half a set allocated
                return nil
            }
            made.append(b)
        }
        streamBlocks = (made[0], made[1], made[2])
        streamRunning = false
        return streamBlocks
    }

    /// HID PID Device Reset: frees every effect the base holds, then actuators back on at full device gain.
    private func resetEffects() {
        send([0x1C, 4])
        Thread.sleep(forTimeInterval: 0.15)
        blocks = [:]; constantBlock = nil; rollBlock = nil; pitchBlock = nil
        streamBlocks = nil; streamRunning = false; sent = (0, 0, 0)
        send([0x1C, 3])
        send([0x1C, 1])
        send([0x1D, 255])
    }

    private func restartStream(_ b: (left: UInt8, right: UInt8, pitch: UInt8)) {
        setEffect(b.left, .constant, durationMS: 0xFFFF, direction: 9000, axes: 0b111)
        setEffect(b.right, .constant, durationMS: 0xFFFF, direction: 27000, axes: 0b111)
        setEffect(b.pitch, .constant, durationMS: 0xFFFF, direction: 0, axes: 0b010)
        for blk in [b.left, b.right, b.pitch] { streamSend([0x1A, blk, 1, 1]) }
        // magnitudes survive a restart only if re-sent
        streamSend([0x15, b.left] + i16(sent.l)); streamSend([0x15, b.right] + i16(sent.r)); streamSend([0x15, b.pitch] + i16(sent.p))
        streamRunning = true
        streamStartedAt = Date()
    }

    private func streamSend(_ r: [UInt8]) {
        streamSends += 1
        if stick.setOutput(r) != kIOReturnSuccess { streamFailures += 1; lastError = String(format: "Report 0x%02X failed", r[0]) }
    }

    // MARK: - effects

    private func applyConditions(_ f: FeelSettings) {
        condition(.spring, coef: f.spring, offsets: (f.centerX, f.centerY))
        condition(.damper, coef: f.damper, offsets: (0, 0))
        condition(.friction, coef: f.friction, offsets: (0, 0))
        condition(.inertia, coef: f.inertia, offsets: (0, 0))
    }

    private func condition(_ type: PIDEffect, coef: Double, offsets: (Double, Double)) {
        let existing = blocks[type]
        if coef <= 0.001 {
            if let b = existing { send([0x1A, b, 3, 0]) } // stop
            return
        }
        guard let b = existing ?? create(type) else { return }
        let started = existing != nil
        blocks[type] = b
        if !started { setEffect(b, type, durationMS: 0xFFFF, direction: 0, axes: 0b011) }
        let c = Int(min(1, coef) * 32767)
        for (axis, off) in [(0, offsets.0), (1, offsets.1)] {
            // [0x13, block, paramBlockOffset(axis), cpOffset i16, +coef i16, -coef i16, +sat u16, -sat u16, deadband u16]
            send([0x13, b, UInt8(axis)] + i16(Int(off * 32767)) + i16(c) + i16(c) + u16(32767) + u16(32767) + u16(0))
        }
        if !started { send([0x1A, b, 1, 1]) } // start, once
    }

    /// Feature 0x21 asks for a new effect; feature 0x22 answers with its block index.
    private func create(_ type: PIDEffect) -> UInt8? {
        guard stick.setFeature([0x21, type.rawValue, 0, 0]) == kIOReturnSuccess,
              let load = stick.getFeature(0x22, length: 5), load.count >= 3, load[2] == 1, load[1] > 0 else {
            lastError = "The base didn't accept a new \(type) effect."
            return nil
        }
        return load[1]
    }

    private func setEffect(_ b: UInt8, _ type: PIDEffect, durationMS: UInt16, direction: UInt16, axes: UInt8) {
        var r: [UInt8] = [0x11, b, type.rawValue]
        r += u16(Int(durationMS))      // 0xFFFF = infinite
        r += u16(0)                    // trigger repeat interval
        r += u16(0)                    // sample period (device default)
        r += u16(0)                    // start delay
        r += [255]                     // effect gain (device gain does the scaling)
        r += [0xFF]                    // trigger button: none
        r += [axes]                    // bit 0 X, bit 1 Y, bit 2 use the polar direction
        r += u16(Int(direction)) + u16(0)
        r += u16(0) + u16(0)           // type-specific block offsets
        send(r)
    }

    private func send(_ r: [UInt8]) {
        let res = stick.setOutput(r)
        if res != kIOReturnSuccess { lastError = String(format: "Report 0x%02X failed (0x%08X)", r[0], res) }
    }

    private func i16(_ v: Int) -> [UInt8] { let c = Int16(clamping: v); return [UInt8(truncatingIfNeeded: c), UInt8(truncatingIfNeeded: c >> 8)] }
    private func u16(_ v: Int) -> [UInt8] { let c = UInt16(clamping: v); return [UInt8(c & 0xFF), UInt8(c >> 8)] }
}
