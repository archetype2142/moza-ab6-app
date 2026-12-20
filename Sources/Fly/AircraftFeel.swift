// Force profiles per aircraft, for the picker. trim-core holds the profiles, follows the sim's aircraft and keeps
// each aircraft's tuned knobs; CoreBridge loads the list here.

import Foundation

struct AircraftProfile: Identifiable, Equatable {
    let id: String
    let name: String
    let detail: String

    static let other = AircraftProfile(id: "other", name: "Other aircraft", detail: "Your own settings for anything without a profile.")

    @MainActor private(set) static var choices: [AircraftProfile] = [other]

    @MainActor static func load(_ list: [TrimCoreAircraftChoice]) {
        let c = list.map { AircraftProfile(id: $0.id, name: $0.name, detail: $0.detail) }
        if c != choices && !c.isEmpty { choices = c }
    }

    @MainActor static func find(_ id: String) -> AircraftProfile { choices.first { $0.id == id } ?? other }
}
