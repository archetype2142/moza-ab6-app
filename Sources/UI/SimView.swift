import SwiftUI
import simd

/// MSFS: the flight deck for the aircraft on the PC (UI/Deck), on this page or in its own window for a second
/// screen. The stick's forces and the stick going to the PC work on every page; their settings sit behind the
/// deck's settings button.
struct SimView: View {
    @Bindable var model: AppModel
    var inWindow = false
    @Environment(\.openWindow) private var openWindow

    private var link: SimLink { model.simLink }
    private var sim: FlightSim { model.flight }

    /// Play: the game shelf until a game sends flight data, then the deck. The deck's Games key goes back to
    /// the shelf; "Open deck" opens the deck without a flight. The separate deck window is always the deck.
    @State private var shelfChosen = false
    @State private var deckChosen = false
    private var showDeck: Bool { inWindow || deckChosen || (link.live && !shelfChosen) }

    var body: some View {
        Group {
            if showDeck {
                DeckView(d: link.shown, fast: { [link] in link.fresh && link.latest?.menu != true ? link.latest : nil }, status: status, trail: DeckTrail.shared,
                         send: { model.simEvent($0, $1) }, aircraft: model.aircraft,
                         openWindow: inWindow ? nil : { openWindow(id: "deck") },
                         onGames: inWindow ? nil : { shelfChosen = true; deckChosen = false }) {
                    SimSettings(model: model)
                }
            } else {
                GameShelf(model: model) { deckChosen = true; shelfChosen = false }
            }
        }
        // a flight starting takes the page to the deck again
        .onChange(of: link.live) { _, live in if live { shelfChosen = false } }
    }

    private var status: DeckStatus {
        var s = DeckStatus()
        // in MSFS's menus, or paused, the sim sends made-up numbers: the deck rests until you fly again
        let paused = link.live && link.shown?.menu == true
        s.live = link.live && !paused
        s.paused = paused
        let game = link.shown?.isDCS == true ? "DCS" : "MSFS"
        s.text = model.dcsExportMissing ? AppModel.dcsExportMissingText
            : paused ? "In \(game)'s menus, or paused. The deck wakes up when you're flying."
            : model.feelSim || link.live ? link.status : "Feel the sim is off."
        s.perSecond = link.packetsPerSecond
        s.sim = link.shown?.isDCS == true ? "DCS" : "MSFS"
        s.stick = stickText
        s.stickOn = model.sendStick && (link.pcStick.hasPrefix("vjoy") || link.pcStick == "xbox")
        s.force = forceText
        s.forceOn = sim.liveNow && model.forceOn && !model.forceHalted
        s.note = sim.liveNote ?? (sim.apFlying ? "Autopilot has the stick" : nil)
        return s
    }

    private var stickText: String {
        if !model.sendStick { return "Stick not sent" }
        switch link.pcStick {
        case let s where s.hasPrefix("vjoy"): return "vJoy"
        case "xbox": return "Xbox pad"
        case "none": return "No joystick on PC"
        default: return "Stick waiting"
        }
    }

    private var forceText: String {
        if !model.connected { return "No stick" }
        if model.forceHalted { return "Force stopped" }
        if !model.feelSim { return "Feel off" }
        return sim.liveNow ? String(format: "Force %.0f%%", simd_length(model.forceNow) * 100) : "Force waiting"
    }
}

extension DeckTrail {
    static let shared = DeckTrail()
}

/// The stick and feel settings, behind the flight deck's settings button.
struct SimSettings: View {
    @Bindable var model: AppModel
    private var link: SimLink { model.simLink }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                SectionLabel(text: "Stick").padding(.bottom, 8)
                stickSection
                SectionLabel(text: "Feel").padding(.top, 24).padding(.bottom, 8)
                AircraftFeelPicker(model: model).padding(.bottom, 16)
                feel
                SectionLabel(text: "Recording").padding(.top, 24).padding(.bottom, 8)
                recordSection
                Text("⌘. stops all force at once.")
                    .font(.system(size: 11)).foregroundStyle(Theme.ink4)
                    .padding(.top, 20)
            }
            .padding(20)
        }
        .background(Theme.ground)
    }

    private var stickSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            toggle("Send this stick to the PC", "MSFS sees it as a joystick: vJoy if it's installed on the PC, else an Xbox pad.",
                   $model.sendStick)
            toggle("Mini stick acts as a hat", "The POV mini stick also works the joystick's hat on the PC: up, right, down, left. DCS's hat trims and MSFS's hat view pan use it.",
                   $model.thumbAsHat)
            if let d = link.live ? link.shown : nil, model.sendStick, link.pcStick != "" {
                let mine = simd_length(SIMD2(model.state.normalized(0), model.state.normalized(1)))
                let theirs = simd_length(SIMD2(d.yokeX, d.yokeY))
                Text(mine > 0.25 && theirs < 0.03
                     ? "MSFS isn't flying with it yet: in MSFS's Controls, pick the \(link.pcStick == "xbox" ? "Xbox controller" : "vJoy device") and bind its axes."
                     : String(format: "MSFS's stick: %+.2f, %+.2f", d.yokeX, d.yokeY))
                    .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
                    .fixedSize(horizontal: false, vertical: true)
            }
            toggle("Slider is the throttle, dial is the mixture",
                   "Works in any MSFS aircraft with no binding in MSFS. Each starts once you move it.",
                   $model.leversToSim)
            if model.leversToSim {
                HStack(spacing: 16) {
                    Toggle("Reverse slider", isOn: $model.reverseSlider)
                    Toggle("Reverse dial", isOn: $model.reverseDial)
                }
                .toggleStyle(.checkbox).controlSize(.small).font(.system(size: 12))
            }
            if model.leversToSim, !model.axisIsLive(6) || !model.axisIsLive(7) {
                Text(!model.axisIsLive(6) && !model.axisIsLive(7) ? "Move the slider and the dial once, end to end, to wake them."
                     : !model.axisIsLive(6) ? "Move the slider once, end to end, to wake it." : "Turn the dial once, end to end, to wake it.")
                    .font(.system(size: 11.5)).foregroundStyle(Theme.ink3)
            }
            toggle("Autopilot moves the stick", "With the autopilot on, the stick follows the controls by itself. Grab it to take over.",
                   $model.apMovesStick)
            toggle("Stick follows sim trim", "The stick rests where the sim's elevator and aileron trim put it, and goes to the sim measured from there, so the trim isn't counted twice.",
                   $model.followSimTrim)
            toggle("Travel shrinks with speed", "As airspeed builds, a firm wall closes in on the stick's travel, as the air loads a real elevator and ailerons.",
                   $model.travelShrink)
            toggle("Speed feel from air pressure", "The stick stiffens with the sim's dynamic pressure rather than airspeed alone, so the same speed feels lighter in thin air up high.",
                   $model.dynPressure)
            if model.followSimTrim {
                knob("Trim follow", "How much of the sim's trim the stick follows. 100% moves it as far as the trim (as MOZA's Full); MOZA suggests 20% for a lighter touch.", $model.followSimTrimRatio)
            }
            HStack {
                Text("Autopilot light").font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.ink)
                Spacer()
                Picker("Autopilot light", selection: Bindable(link).autopilotButton) {
                    Text("Off").tag(Int?.none)
                    ForEach(1...8, id: \.self) { n in Text("Button \(n)").tag(Int?.some(n)) }
                }
                .labelsHidden().controlSize(.small).frame(width: 110)
                .disabled(!model.lightsReady)
                .help("This base button glows green while the sim's autopilot is on")
            }
        }
    }

    private var recordSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Toggle(isOn: Binding(get: { model.recording }, set: { $0 ? model.startRecording() : model.stopRecording() })) {
                Text("Record this flight").font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.ink)
            }
            .toggleStyle(.switch).controlSize(.small).tint(Theme.live)
            Text("Saves the flight data and every force Trim sends, so the shared core can be checked against how the stick feels. Stops by itself after 15 minutes. About 5 MB a minute.")
                .font(.system(size: 11)).foregroundStyle(Theme.ink4)
                .fixedSize(horizontal: false, vertical: true)
            if let f = model.recordingFile {
                Text((f as NSString).lastPathComponent).font(Theme.mono(10.5)).foregroundStyle(Theme.live).lineLimit(1).truncationMode(.middle)
            }
            Button("Show recordings in Finder") {
                try? FileManager.default.createDirectory(at: model.recordingsFolder, withIntermediateDirectories: true)
                NSWorkspace.shared.open(model.recordingsFolder)
            }
            .buttonStyle(.link).font(.system(size: 11.5))
        }
    }

    private var feel: some View {
        VStack(alignment: .leading, spacing: 16) {
            toggle("Feel the sim", "Whenever MSFS data comes in, the stick loads up, shakes and bumps with the aircraft.", $model.feelSim)
            knob("Strength", "Scales every force Trim makes.", $model.feel.strength)
            knob("Centring", "Pulls the stick to the middle even when parked, on top of the base's own Centre spring.", $model.simFeel.centring)
            knob("Heavier with G", "Pitch loads up as you pull.", $model.simFeel.gWeight)
            knob("Heavier with speed", "Both axes stiffen as airspeed builds.", $model.simFeel.speedWeight)
            knob("Roll's share", "How much of that weight reaches roll.", $model.simFeel.rollShare)
            knob("Stall buffet and overspeed", "Shudder near the stall and past the red line.", $model.simFeel.buffet)
            knob("Turbulence", "Bumps and gusts from the aircraft's own accelerations.", $model.simFeel.turbulence)
            knob("Runway and touchdown", "Rumble on the ground, a thump on landing.", $model.simFeel.ground)
            knob("Engine", "The engine's beat through the airframe.", $model.simFeel.engine)
            knob("Gear and flaps", "Rumble while they move, a clunk as the gear locks.", $model.simFeel.systems)
        }
    }

    private func toggle(_ title: String, _ detail: String, _ v: Binding<Bool>) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Toggle(isOn: v) {
                Text(title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.ink)
            }
            .toggleStyle(.switch).controlSize(.small).tint(Theme.live)
            Text(detail).font(.system(size: 11)).foregroundStyle(Theme.ink4)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func knob(_ title: String, _ detail: String, _ v: Binding<Double>) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.ink)
                Spacer()
                Text(percent(v.wrappedValue, signed: false)).font(Theme.mono(11)).foregroundStyle(Theme.ink3)
            }
            Slider(value: v, in: 0...1).tint(Theme.live).controlSize(.small).accessibilityLabel(title)
            Text(detail).font(.system(size: 11)).foregroundStyle(Theme.ink4)
        }
    }
}
