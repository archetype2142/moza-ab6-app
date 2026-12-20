import TrimCore
import Foundation
import Observation

/// Drive's controls: keys (or the base's lever) to throttle, brake and clutch, eased like a foot would, sent to the
/// core 60 times a second while Drive runs. The car itself, and what it puts through the lever, live in trim-feel.
@MainActor @Observable
final class DriveController {
    enum ThrottleSource: String, CaseIterable, Identifiable {
        case keys = "Keys", lever = "Base lever"
        var id: String { rawValue }
    }

    private(set) var running = false
    var autoClutch = UserDefaults.standard.object(forKey: "trim.driveAutoClutch") as? Bool ?? true {
        didSet { UserDefaults.standard.set(autoClutch, forKey: "trim.driveAutoClutch") }
    }
    var throttleSource = ThrottleSource(rawValue: UserDefaults.standard.string(forKey: "trim.driveThrottle") ?? "") ?? .keys {
        didSet { UserDefaults.standard.set(throttleSource.rawValue, forKey: "trim.driveThrottle") }
    }
    /// How hard the lever shakes, 0…2.
    var shake = UserDefaults.standard.object(forKey: "trim.driveShake") as? Double ?? 1 {
        didSet { UserDefaults.standard.set(shake, forKey: "trim.driveShake") }
    }
    var soundOn = UserDefaults.standard.object(forKey: "trim.driveSound") as? Bool ?? true {
        didSet { UserDefaults.standard.set(soundOn, forKey: "trim.driveSound") }
    }

    /// Held keys.
    @ObservationIgnored var gas = false
    @ObservationIgnored var brakeKey = false
    @ObservationIgnored var clutchKey = false
    @ObservationIgnored private(set) var throttle = 0.0
    @ObservationIgnored private(set) var brake = 0.0
    @ObservationIgnored private(set) var clutch = 0.0
    @ObservationIgnored private var ignition: UInt32 = 0
    @ObservationIgnored private var reset: UInt32 = 0
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private let audio = EngineAudio()
    @ObservationIgnored private var soundPlaying = false
    @ObservationIgnored private weak var model: AppModel?

    init(model: AppModel) { self.model = model }

    func start() {
        guard !running, let model else { return }
        running = true
        if !model.forceOn && !model.forceHalted { model.setForce(true) }
        ignition &+= 1 // turn the key as Drive starts
        timer = Timer.scheduledTimer(withTimeInterval: 1 / 60, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        tick()
    }

    func stop() {
        guard running else { return }
        running = false
        timer?.invalidate(); timer = nil
        gas = false; brakeKey = false; clutchKey = false
        throttle = 0; brake = 0; clutch = 0
        model?.bridge.send(.drive(controls: nil))
        audio.stop()
        soundPlaying = false
    }

    func turnKey() { ignition &+= 1 }
    func resetCar() { reset &+= 1 }

    private func ease(_ v: Double, _ on: Bool, up: Double, down: Double) -> Double {
        on ? min(1, v + up / 60) : max(0, v - down / 60)
    }

    private func tick() {
        guard running, let model else { return }
        switch throttleSource {
        case .keys: throttle = ease(throttle, gas, up: 3.5, down: 6)
        case .lever:
            let a = model.state.axes.count > 6 ? Double(model.state.axes[6]) / 65535 : 0
            throttle = min(1, max(0, model.reverseSlider ? 1 - a : a))
        }
        brake = ease(brake, brakeKey, up: 4, down: 8)
        clutch = ease(clutch, clutchKey, up: 9, down: 3.2) // down fast, let it out slower
        model.bridge.send(.drive(controls: DriveControls(
            throttle: throttle, brake: brake, clutch: clutch, autoClutch: autoClutch, ignition: ignition, reset: reset, shake: shake)))
        if soundOn, let d = model.drive {
            audio.set(.init(on: true, rpm: d.rpm, throttle: d.throttle, running: d.engineOn || d.cranking,
                            limiter: d.limiter, grinding: d.grinding, speed: d.speedKmh / 3.6))
            soundPlaying = true
        } else if soundPlaying {
            audio.stop()
            soundPlaying = false
        }
    }
}
