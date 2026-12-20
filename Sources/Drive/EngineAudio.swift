import AVFoundation

/// Drive's engine, made on the fly like the flight sounds: a four-cylinder's firing note and its harmonics, intake
/// roar with the throttle, the limiter's stutter, a grinding gear, and the road. The main actor writes `Params`;
/// the audio thread glides toward them, so nothing clicks.
final class EngineAudio: @unchecked Sendable {
    struct Params {
        var on = false
        var rpm = 0.0
        var throttle = 0.0
        var running = false
        var limiter = false
        var grinding = false
        var speed = 0.0 // m/s
        var volume = 0.7
    }

    private let engine = AVAudioEngine()
    private var node: AVAudioSourceNode?
    private let lock = NSLock()
    private var params = Params()

    private var sr = 44_100.0
    private var t = 0.0
    private var phase = 0.0, sub = 0.0, grindPhase = 0.0
    private var lv = (rpm: 0.0, load: 0.0, level: 0.0, road: 0.0, grind: 0.0, cut: 1.0)
    private var lp = [Double](repeating: 0, count: 4)
    private var rng: UInt64 = 0x9E3779B97F4A7C15

    func set(_ p: Params) {
        lock.lock(); params = p; lock.unlock()
        if p.on && !engine.isRunning { start() }
    }

    func stop() {
        lock.lock(); params.on = false; lock.unlock()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { [self] in
            lock.lock(); let on = params.on; lock.unlock()
            if !on { engine.stop() }
        }
    }

    private func start() {
        if node == nil {
            let out = engine.outputNode.inputFormat(forBus: 0)
            sr = out.sampleRate > 0 ? out.sampleRate : 44_100
            guard let fmt = AVAudioFormat(standardFormatWithSampleRate: sr, channels: 1) else { return }
            let n = AVAudioSourceNode(format: fmt) { [unowned self] _, _, frames, abl -> OSStatus in
                render(Int(frames), UnsafeMutableAudioBufferListPointer(abl))
                return noErr
            }
            engine.attach(n)
            engine.connect(n, to: engine.mainMixerNode, format: fmt)
            node = n
        }
        try? engine.start()
    }

    private func noise() -> Double {
        rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17
        return Double(rng % 20_000) / 10_000 - 1
    }

    private func low(_ i: Int, _ x: Double, _ hz: Double) -> Double {
        let a = min(1, 2 * Double.pi * hz / sr)
        lp[i] += (x - lp[i]) * a
        return lp[i]
    }

    private func render(_ frames: Int, _ abl: UnsafeMutableAudioBufferListPointer) {
        lock.lock(); let p = params; lock.unlock()
        let g = 1 / sr
        let glide = min(1, 30 * g), slow = min(1, 6 * g)
        for f in 0..<frames {
            t += g
            lv.rpm += (p.rpm - lv.rpm) * glide
            lv.load += (p.throttle - lv.load) * slow
            lv.level += ((p.on && p.running ? 1 : 0) - lv.level) * slow
            lv.road += ((p.on ? min(1, p.speed / 45) : 0) - lv.road) * slow
            lv.grind += ((p.on && p.grinding ? 1 : 0) - lv.grind) * min(1, 40 * g)
            // the limiter cuts the sparks about eleven times a second
            let cutTarget = p.limiter ? (sin(2 * .pi * 11 * t) > 0 ? 0.25 : 1) : 1
            lv.cut += (cutTarget - lv.cut) * min(1, 200 * g)

            let fire = max(10, lv.rpm / 60 * 2) // a four fires twice a revolution
            phase += 2 * .pi * fire * g
            if phase > 2 * .pi { phase -= 2 * .pi }
            sub += .pi * fire * g
            if sub > 2 * .pi { sub -= 2 * .pi }
            let bright = 0.15 + 0.6 * lv.load
            var note = sin(phase) + 0.62 * sin(2 * phase + 0.4) * (0.6 + bright)
            note += 0.42 * sin(3 * phase + 1.1) * bright + 0.25 * sin(4 * phase + 0.7) * bright
            note += 0.35 * sin(sub) // the uneven burble under it
            let pulse = 0.75 + 0.25 * sin(phase)
            var x = note * pulse * (0.32 + 0.25 * lv.load) * lv.level * lv.cut
            x += low(0, noise(), 900 + lv.rpm * 0.25) * 0.5 * lv.load * min(1, lv.rpm / 5000) * lv.level
            x += low(1, noise(), 160) * 0.9 * lv.road + low(2, noise(), 900) * 0.12 * lv.road * lv.road
            if lv.grind > 0.001 {
                grindPhase += 2 * .pi * 46 * g
                let rasp = low(3, noise(), 2400) * (0.6 + 0.4 * sin(grindPhase))
                x += rasp * 0.9 * lv.grind
            }
            let s = Float(tanh(x * 0.9) * p.volume * 0.5)
            for b in abl { b.mData?.assumingMemoryBound(to: Float.self)[f] = s }
        }
    }
}
