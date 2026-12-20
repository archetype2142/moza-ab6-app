import Foundation
import simd

/// Usable travel. The AB6 gets much stiffer at about three quarters of the range its sensor reports
/// (measured 2026-12-20: Trim's motors at 0.6 torque stop at 73% forward; a hard push by hand gets through).
/// None of MOZA's documented settings causes it or moves it. So Trim measures where that wall sits in each
/// direction and treats it as full deflection: the plot, the flight demos and the stick sent to MSFS all
/// reach 100% at the wall, and pushing through it just stays at 100%.
struct TravelLimits: Codable, Equatable {
    /// Each a fraction of the sensor's half range, 0.5…1. 1 = no scaling.
    var left = 1.0, right = 1.0, forward = 1.0, back = 1.0
    var isFull: Bool { self == TravelLimits() }

    /// Raw sensor value (u16) → usable value (u16), roll (axis 0) or pitch (axis 1; + is back).
    func shape(_ raw: UInt16, axis: Int) -> UInt16 {
        let v = (Double(raw) - 32767.5) / 32767.5
        let lim = axis == 0 ? (v < 0 ? left : right) : (v < 0 ? forward : back)
        let u = max(-1, min(1, v / max(0.5, lim)))
        return UInt16(max(0, min(65535, (u * 32767.5 + 32767.5).rounded())))
    }
}

/// One direction of the travel finder: where it pushes, and what it measured.
struct TravelProbe {
    enum Dir: CaseIterable { case forward, back, left, right }
    var order: [Dir] = Dir.allCases
    var index = 0
    var phase = 0                 // 0 pushing out, 1 settling back to centre
    var phaseStart = 0.0
    var samples: [Double] = []
    var found = TravelLimits()
    var savedTrim = SIMD2<Double>(0, 0)
}

extension AppModel {
    static let travelKey = "trim.travel"

    func loadTravel() {
        if let d = UserDefaults.standard.data(forKey: Self.travelKey),
           let t = try? JSONDecoder().decode(TravelLimits.self, from: d) { travel = t }
    }

    func saveTravel() {
        if let d = try? JSONEncoder().encode(travel) { UserDefaults.standard.set(d, forKey: Self.travelKey) }
    }

    func resetTravel() {
        travel = TravelLimits()
        saveTravel()
    }

    var canFindTravel: Bool { connected && !forceHalted && !flight.liveNow && travelProbe == nil }

    /// Starts the finder: the motors push the stick out in each of the four directions in turn and Trim notes
    /// where it stops. About 16 s, hands off. Uses the trim hold (capped at 0.6 of the base's torque).
    func findTravel() {
        guard canFindTravel else { return }
        if !forceOn { setForce(true) }
        var p = TravelProbe()
        p.savedTrim = trimPoint
        p.phaseStart = Date.timeIntervalSinceReferenceDate
        travel = TravelLimits()          // measure on the raw sensor
        travelProbe = p
        aimProbe(p)
    }

    func cancelTravel() {
        guard let p = travelProbe else { return }
        travelProbe = nil
        travel = loadSavedTravel()
        setTrim(x: p.savedTrim.x, y: p.savedTrim.y)
    }

    private func loadSavedTravel() -> TravelLimits {
        guard let d = UserDefaults.standard.data(forKey: Self.travelKey),
              let t = try? JSONDecoder().decode(TravelLimits.self, from: d) else { return TravelLimits() }
        return t
    }

    private func aimProbe(_ p: TravelProbe) {
        guard p.phase == 0, p.index < p.order.count else { setTrim(x: 0, y: 0); return }
        switch p.order[p.index] {
        case .forward: setTrim(x: 0, y: -1)
        case .back: setTrim(x: 0, y: 1)
        case .left: setTrim(x: -1, y: 0)
        case .right: setTrim(x: 1, y: 0)
        }
    }

    /// Called from the input loop with the raw (unshaped) roll and pitch.
    func tickTravel(now: Double, raw: SIMD2<Double>) {
        guard var p = travelProbe else { return }
        if forceHalted || !forceOn || flight.liveNow { cancelTravel(); return }
        let t = now - p.phaseStart
        if p.phase == 0 {
            // the trim point glides out (~0.7 s), the stick follows and the integral builds; read the last 0.5 s
            if t > 2.6 {
                let v = p.order[p.index]
                p.samples.append(abs(v == .left || v == .right ? raw.x : raw.y))
            }
            if t > 3.1 {
                let reach = p.samples.isEmpty ? 1 : p.samples.reduce(0, +) / Double(p.samples.count)
                let lim = max(0.5, min(1, reach))
                switch p.order[p.index] {
                case .forward: p.found.forward = lim
                case .back: p.found.back = lim
                case .left: p.found.left = lim
                case .right: p.found.right = lim
                }
                p.samples = []
                p.phase = 1
                p.phaseStart = now
                setTrim(x: 0, y: 0)
            }
        } else if t > 1.3 {
            p.index += 1
            p.phase = 0
            p.phaseStart = now
            if p.index >= p.order.count {
                travelProbe = nil
                travel = p.found
                saveTravel()
                setTrim(x: p.savedTrim.x, y: p.savedTrim.y)
                return
            }
            aimProbe(p)
        }
        travelProbe = p
    }

    /// 0…1 through the finder, for the progress bar.
    var travelProgress: Double? {
        guard let p = travelProbe else { return nil }
        return min(1, (Double(p.index) + (p.phase == 0 ? 0 : 0.8)) / Double(p.order.count))
    }
}
