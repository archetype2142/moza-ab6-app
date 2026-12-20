import AVFoundation

/// The sim's sound, made on the fly: no samples. Jet whine and rumble from the throttle, wind from airspeed,
/// thumps from turbulence, a shudder from buffet, the gun, thunder, and the stall and overspeed warnings.
/// The main actor writes `Params`; the audio thread reads a copy each buffer and glides every level, so
/// nothing clicks.
final class FlightAudio: @unchecked Sendable {
    struct Params {
        var on = false
        var speed = 0.0          // m/s
        var throttle = 0.0       // 0…1
        var turbulence = 0.0     // 0…1
        var buffet = 0.0         // 0…1
        var load = 1.0           // G
        var firing = false
        var stallWarning = false
        var overspeed = false
        var thunder = 0          // bump to fire one clap
        var volume = 0.8
        var afterburner = false
        var seeker = 0           // 0 off, 1 tracking (growl), 2 locked (steady tone)
        var launches = 0         // bump to play a launch roar
    }

    private let engine = AVAudioEngine()
    private var node: AVAudioSourceNode?
    private let lock = NSLock()
    private var params = Params()

    // audio-thread state
    private var sr = 44_100.0
    private var t = 0.0
    private var lp = [Double](repeating: 0, count: 8)
    private var lv = (wind: 0.0, whine: 0.0, rumble: 0.0, turb: 0.0, buffet: 0.0, master: 0.0, pitch: 0.0)
    private var gunEnv = 0.0, gunNext = 0.0
    private var thunderEnv = 0.0, thunderSeen = 0
    private var thumpEnv = 0.0, thumpFreq = 50.0
    private var phase = (whine: 0.0, whine2: 0.0, thump: 0.0, warn: 0.0, buffet: 0.0)
    private var rng: UInt64 = 0x2545F4914F6CDD1D
    private var burnerLv = 0.0, launchEnv = 0.0, launchSeen = 0
    private var seekPhase = 0.0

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
        return Double(rng % 20_001) / 10_000 - 1
    }

    /// One-pole low-pass on slot `i`.
    private func low(_ i: Int, _ x: Double, _ hz: Double) -> Double {
        let a = 1 - exp(-2 * .pi * hz / sr)
        lp[i] += (x - lp[i]) * a
        return lp[i]
    }

    private func render(_ frames: Int, _ abl: UnsafeMutableAudioBufferListPointer) {
        lock.lock(); let p = params; lock.unlock()
        guard let buf = abl.first?.mData?.assumingMemoryBound(to: Float.self) else { return }
        let dt = 1 / sr
        let glide = 1 - exp(-dt / 0.08)

        let v = max(0, p.speed)
        let windT = p.on ? min(1, pow(v / 260, 2)) * 0.32 : 0
        let whineT = p.on ? 0.05 + p.throttle * 0.07 : 0
        let rumbleT = p.on ? 0.1 + p.throttle * 0.22 : 0
        let turbT = p.on ? p.turbulence * 0.55 : 0
        let buffetT = p.on ? p.buffet * 0.5 : 0
        let masterT = p.on ? p.volume : 0
        let pitchT = 220 + p.throttle * 260 + v * 0.4
        if p.thunder != thunderSeen { thunderSeen = p.thunder; thunderEnv = 1 }
        if p.launches != launchSeen { launchSeen = p.launches; launchEnv = 1 }
        let burnerT = p.on && p.afterburner ? 0.55 : 0

        for i in 0..<frames {
            lv.wind += (windT - lv.wind) * glide
            lv.whine += (whineT - lv.whine) * glide
            lv.rumble += (rumbleT - lv.rumble) * glide
            lv.turb += (turbT - lv.turb) * glide
            lv.buffet += (buffetT - lv.buffet) * glide
            lv.master += (masterT - lv.master) * glide
            lv.pitch += (pitchT - lv.pitch) * glide * 0.3

            let n = noise()
            // wind: brighter as speed rises
            var s = low(0, n, 250 + v * 7) * lv.wind * 2.2
            // jet: a whine and its fifth, over a low roar
            phase.whine += 2 * .pi * lv.pitch * dt
            phase.whine2 += 2 * .pi * lv.pitch * 1.5 * dt
            s += (sin(phase.whine) * 0.6 + sin(phase.whine2) * 0.25) * lv.whine
            s += low(1, n, 90) * lv.rumble * 3.2
            // turbulence: random low thumps
            if thumpEnv < 0.05 && lv.turb > 0.02 && noise() > 1 - 0.0006 * (0.4 + lv.turb * 3) {
                thumpEnv = 0.6 + 0.4 * abs(noise()); thumpFreq = 38 + 30 * abs(noise())
            }
            thumpEnv *= exp(-dt / 0.14)
            phase.thump += 2 * .pi * thumpFreq * dt
            s += sin(phase.thump) * thumpEnv * lv.turb * 1.6
            s += low(2, n, 160) * lv.turb * 1.4
            // buffet: a rough shudder
            phase.buffet += 2 * .pi * 14.5 * dt
            s += low(3, n, 120) * (0.5 + 0.5 * sin(phase.buffet)) * lv.buffet * 4
            // guns: a burst every 1/22 s
            if p.firing && p.on {
                if t >= gunNext { gunEnv = 1; gunNext = t + 1.0 / 22 }
            }
            gunEnv *= exp(-dt / 0.012)
            s += (low(4, n, 2200) * 1.6 + low(5, n, 180) * 3) * gunEnv * 0.55
            // thunder: a long low roll
            thunderEnv *= exp(-dt / 1.1)
            s += low(6, low(7, n, 70), 120) * thunderEnv * 9
            // warnings: stall horn, overspeed clacker
            if p.on && p.stallWarning {
                phase.warn += 2 * .pi * 640 * dt
                let gate = sin(2 * .pi * 4 * t) > 0 ? 1.0 : 0.0
                s += sin(phase.warn) * 0.09 * gate
            } else if p.on && p.overspeed {
                let k = (t * 9).truncatingRemainder(dividingBy: 1)
                s += (k < 0.06 ? noise() : 0) * 0.25
            }
            // afterburner: a deep, ragged roar
            burnerLv += (burnerT - burnerLv) * glide * 0.5
            s += (low(1, n, 140) * 2.4 + low(4, n, 900) * 0.5) * burnerLv
            // missile launch: a tearing whoosh
            launchEnv *= exp(-dt / 0.7)
            s += low(5, n, 1500) * launchEnv * 1.1
            // the seeker: a growl while tracking, a steady tone when locked
            if p.on && p.seeker > 0 {
                let f = p.seeker == 2 ? 1250.0 : 420 + 60 * sin(2 * .pi * 7 * t)
                seekPhase += 2 * .pi * f * dt
                s += sin(seekPhase) * (p.seeker == 2 ? 0.09 : 0.06)
            }
            t += dt
            buf[i] = Float(tanh(s * lv.master))
        }
        for b in abl.dropFirst() {
            b.mData?.copyMemory(from: buf, byteCount: Int(b.mDataByteSize))
        }
    }
}
