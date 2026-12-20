import Foundation
import simd

/// Flight recordings for the Rust core's golden tests (docs/core-plan.md §2 trim-replay). While "Record flights"
/// is on, every force tick goes to a JSONL file in ~/Library/Logs/Trim/recordings, with the packets and DCS force
/// lines that drove it and the settings in force. Nothing here changes what the stick does.
///
/// Lines, one JSON object each, `k` says which:
///   cfg   {t, feel, simFeel, aircraft}                 at the start and whenever a setting changes
///   sim   {t, obj}                                     each packet SimLink accepted, as it arrived
///   ffb   {t, o}                                       each DCS force line, as it arrived
///   tick  {t, dt, pos, raw, trim, trimmed, on, halted, live, sim, dcs, out, hold, env}
///         pos/raw: the stick (−1…1, +right, +back), shaped and raw; sim: FlightSim's force before the clamp
///         (null when none); dcs: DCS's synthesised force (null when none); out: the stream force after clamp
///         and envelope; hold: the trim hold's torque; env: the force envelope
/// t is seconds since the reference date, so lines from different threads sort together.
final class FlightRecorder: @unchecked Sendable {
    static let folder = FileManager.default.homeDirectoryForCurrentUser
        .appendingPathComponent("Library/Logs/Trim/recordings", isDirectory: true)
    /// A recording stops by itself after this long, so a forgotten switch can't fill the disk (~3 MB a minute at ~120 ticks/s).
    static let maxLength: Double = 15 * 60

    private let queue = DispatchQueue(label: "Trim recorder", qos: .utility)
    private var handle: FileHandle?
    private var buffer = Data()
    private let lock = NSLock()
    private(set) var file: URL?
    private(set) var startedAt = 0.0
    var isOn: Bool { lock.withLock { handle != nil } }

    func start(name: String) -> URL? {
        stop()
        try? FileManager.default.createDirectory(at: Self.folder, withIntermediateDirectories: true)
        let f = DateFormatter()
        f.dateFormat = "yyyy-MM-dd-HHmmss"
        let safe = name.replacingOccurrences(of: "[^A-Za-z0-9_-]+", with: "-", options: .regularExpression)
        let url = Self.folder.appendingPathComponent("\(f.string(from: Date()))-\(safe).jsonl")
        guard FileManager.default.createFile(atPath: url.path, contents: nil),
              let h = try? FileHandle(forWritingTo: url) else { return nil }
        lock.withLock { handle = h; file = url; startedAt = Date.timeIntervalSinceReferenceDate; buffer = Data() }
        return url
    }

    func stop() {
        let (h, rest): (FileHandle?, Data) = lock.withLock {
            let h = handle, b = buffer
            handle = nil; buffer = Data()
            return (h, b)
        }
        guard let h else { return }
        queue.async { try? h.write(contentsOf: rest); try? h.close() }
    }

    /// Appends one line. Cheap on the calling thread: the encoding is JSONSerialization of plain values, the
    /// disk write happens on the recorder's queue every ~64 KB.
    func write(_ obj: [String: Any]) {
        guard let line = try? JSONSerialization.data(withJSONObject: obj, options: [.withoutEscapingSlashes]) else { return }
        lock.lock()
        guard let h = handle else { lock.unlock(); return }
        buffer.append(line)
        buffer.append(0x0A)
        if buffer.count >= 65536 {
            let chunk = buffer
            buffer = Data()
            lock.unlock()
            queue.async { try? h.write(contentsOf: chunk) }
        } else {
            lock.unlock()
        }
    }
}

extension AppModel {
    func startRecording() {
        let name = flight.liveNow ? (simLink.shown?.title ?? "flight") : "no-sim"
        guard recorder.start(name: name) != nil else { return }
        recordedCfg = nil
        recording = true
    }

    func stopRecording() {
        recorder.stop()
        recording = false
    }

    /// Called from tickForce with what went into the force and what came out.
    func recordTick(now: Double, dt: Double, pos: SIMD2<Double>, sim: SIMD2<Double>?, dcs: SIMD2<Double>?,
                    out: SIMD2<Double>, hold hf: SIMD2<Double>, envelope: Double) {
        guard recording else { return }
        if now - recorder.startedAt > FlightRecorder.maxLength { stopRecording(); return }
        let cfg = RecordedCfg(feel: feel, simFeel: simFeel, aircraft: aircraft)
        if cfg != recordedCfg {
            recordedCfg = cfg
            recorder.write(["k": "cfg", "t": now, "feel": Self.plain(feel), "simFeel": Self.plain(simFeel), "aircraft": aircraft])
        }
        func v(_ p: SIMD2<Double>) -> [Double] { [p.x, p.y] }
        let raw = rawXY
        recorder.write([
            "k": "tick", "t": now, "dt": dt, "pos": v(pos), "raw": [raw.x, raw.y],
            "trim": v(trimPoint), "trimmed": isTrimmed, "on": forceOn, "halted": forceHalted, "live": flight.liveNow,
            "sim": sim.map(v) as Any? ?? NSNull(), "dcs": dcs.map(v) as Any? ?? NSNull(),
            "out": v(out), "hold": v(hf), "env": envelope,
        ])
    }

    private static func plain<T: Encodable>(_ v: T) -> Any {
        guard let d = try? JSONEncoder().encode(v), let o = try? JSONSerialization.jsonObject(with: d) else { return NSNull() }
        return o
    }
}

struct RecordedCfg: Equatable {
    var feel: FeelSettings
    var simFeel: SimFeel
    var aircraft: String
}
