// Checks that trim-core's export_mac decodes with the Swift-only app's own Codable types (a rollback reads it):
//   TRIM_EXPORT_TO=/tmp/x.json cargo test -p trim-core --test core settings_go_back   (in core/)
//   swiftc tools/check-mac-export.swift -o /tmp/check && /tmp/check /tmp/x.json
// The Swift-only app's Codable shapes (tools/swift-only-ref ba27e0c), stored properties as written there.
import Foundation
struct KeyCombo: Codable, Hashable { var keyCode: UInt16; var modifiers: UInt64; var label: String }
enum MouseAction: String, Codable { case left, right, middle, scrollUp, scrollDown }
struct MacroStep: Codable, Hashable { var id = UUID(); var key: KeyCombo; var holdMS: Int = 40; var gapMS: Int = 80 }
enum ButtonAction: Codable, Hashable { case joystick; case key(KeyCombo); case mouse(MouseAction); case macro([MacroStep]) }
struct Profile: Codable, Hashable { var id = UUID(); var name: String; var apps: [String] = []; var appNames: [String] = []; var bindings: [Int: ButtonAction] = [:] }
struct FeelSettings: Codable, Equatable { var strength = 0.35; var spring = 0.5; var damper = 0.15; var friction = 0.05; var inertia = 0.0; var centerX = 0.0; var centerY = 0.0 }
struct RGB: Codable, Equatable, Hashable { var r: UInt8, g: UInt8, b: UInt8 }
struct KeyPressLight: Codable, Equatable { enum Mode: String, Codable { case held, toggle }; var mode: Mode; var color: RGB }
struct SimFeel: Codable, Equatable {
    var gWeight = 0.6, speedWeight = 0.4, rollShare = 0.45, turbulence = 0.7, buffet = 0.7, guns = 0.5
    var ground = 0.6, engine = 0.4, systems = 0.6, centring = 0.5, gRange = 6.5, stallOnWarning = true
}
struct TravelLimits: Codable, Equatable { var left = 1.0, right = 1.0, forward = 1.0, back = 1.0 }
struct Saved: Codable {
    var buttonNames: [Int: String]; var axisNames: [Int: String]; var feel: FeelSettings; var profiles: [Profile]?
    var knownButtons: [Int]?; var inputMap: [String: Int]?; var keyPressLights: [Int: KeyPressLight]?; var rowsLinked: Bool?; var simFeel: SimFeel?
}
let o = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))) as! [String: Any]
let s = try JSONDecoder().decode(Saved.self, from: Data((o["trim.v1"] as! String).utf8))
let feels = try JSONDecoder().decode([String: SimFeel].self, from: Data((o["trim.aircraftFeel"] as! String).utf8))
let travel = try JSONDecoder().decode(TravelLimits.self, from: Data((o["trim.travel"] as! String).utf8))
print("v1 ok: profiles \(s.profiles?.count ?? 0), bindings \(s.profiles?.first?.bindings.count ?? 0), names \(s.buttonNames.count), lights \(s.keyPressLights?.count ?? 0), feel \(s.feel.strength)")
print("aircraftFeel ok: \(feels.keys.sorted()), travel ok: \(travel.forward)")
print("others:", ["trim.aircraft", "trim.feelSim", "trim.simAPButton", "twistDeadzone", "trim.baseOriginal"].map { "\($0)=\(o[$0] ?? "nil")" })
