import SwiftUI

/// Which aircraft's force profile is in use. Trim follows MSFS's aircraft; pick one here to override until
/// the sim loads another. Knobs below it tune that aircraft only.
struct AircraftFeelPicker: View {
    @Bindable var model: AppModel

    var body: some View {
        let p = AircraftProfile.find(model.aircraft)
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text("Aircraft").font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.ink)
                Spacer()
                Picker("Aircraft", selection: Binding(get: { model.aircraft }, set: { model.pickAircraft($0) })) {
                    ForEach(AircraftProfile.choices) { Text($0.name).tag($0.id) }
                }
                .labelsHidden().controlSize(.small).frame(width: 190)
            }
            Text(p.detail).font(.system(size: 11)).foregroundStyle(Theme.ink4)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Text(model.aircraftPicked ? "Picked by hand" : "Follows the aircraft in MSFS")
                    .font(.system(size: 11)).foregroundStyle(Theme.ink3)
                Spacer()
                if model.aircraftTuned {
                    Button("Reset to Trim's profile") { model.resetAircraftFeel() }
                        .controlSize(.small).font(.system(size: 11))
                        .help("Put this aircraft's knobs back to Trim's built-in values")
                }
            }
        }
    }
}
