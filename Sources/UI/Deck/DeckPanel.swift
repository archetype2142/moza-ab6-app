import SwiftUI

/// The aircraft's switches, laid out in the order a pilot uses them: start the engine, power up, lights and
/// heat, then the controls. Everything here is one click instead of hunting for it in the streamed cockpit.
struct DeckPanel: View {
    let d: SimData?
    let send: (String, Int) -> Void
    @Environment(\.deckScale) private var s

    var body: some View {
        GeometryReader { g in
            let wide = g.size.width > 900 * s
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 10 * s) {
                    if wide {
                        HStack(alignment: .top, spacing: 10 * s) { start; VStack(spacing: 10 * s) { electrical; lights } }
                    } else {
                        start; electrical; lights
                    }
                    controls
                }
                .padding(2)
            }
        }
        .disabled(d == nil)
    }

    // MARK: start

    private var engineRunning: Bool? { d?.running ?? d.map { $0.rpm > 400 || $0.n1 > 15 } }
    private var piston: Bool { (d?.engineType ?? 0) == 0 && (d?.n1 ?? 0) < 1 }

    private var start: some View {
        DeckGlass {
            VStack(alignment: .leading, spacing: 12 * s) {
                HStack {
                    DeckLabel(text: "Engine start")
                    Spacer()
                    Text(engineRunning == true ? "RUNNING" : engineRunning == false ? "STOPPED" : "–")
                        .deckSys(11.5, .heavy).tracking(0.8)
                        .foregroundStyle(engineRunning == true ? Deck.green : Deck.label)
                }
                HStack(spacing: 8 * s) {
                    DeckKey(title: "AUTO START", on: engineRunning, height: 58, size: 15) { send("ENGINE_AUTO_START", 0) }
                        .help("MSFS's own start-up: it runs the whole checklist for you")
                    DeckKey(title: "SHUT DOWN", height: 58, size: 13) { send("ENGINE_AUTO_SHUTDOWN", 0) }
                        .frame(width: 130 * s)
                }
                if piston {
                    VStack(alignment: .leading, spacing: 6 * s) {
                        DeckLabel(text: "Magnetos")
                        HStack(spacing: 5 * s) {
                            DeckKey(title: "OFF", on: mags == 0, height: 40, size: 12) {
                                // the 2024 C172 flips its right magneto back on a second after the first OFF
                                send("MAGNETO_OFF", 0)
                                DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { send("MAGNETO_OFF", 0) }
                            }
                            DeckKey(title: "R", on: mags == 1, height: 40, size: 12) { send("MAGNETO_RIGHT", 0) }
                            DeckKey(title: "L", on: mags == 2, height: 40, size: 12) { send("MAGNETO_LEFT", 0) }
                            DeckKey(title: "BOTH", on: mags == 3, height: 40, size: 12) { send("MAGNETO_BOTH", 0) }
                            CrankKey(cranking: d?.starter == true) { held in send(held ? "MAGNETO_START" : "MAGNETO_BOTH", 0) }
                        }
                    }
                    VStack(alignment: .leading, spacing: 6 * s) {
                        HStack {
                            DeckLabel(text: "Mixture")
                            Spacer()
                            Text(d?.mixture.map { String(format: "%.0f%%", $0 * 100) } ?? "–").deckNum(14, .bold)
                                .foregroundStyle(d?.mixture == nil ? Deck.dim : Deck.white)
                        }
                        DeckBar(fraction: d?.mixture, color: Deck.red.opacity(0.9))
                        HStack(spacing: 5 * s) {
                            DeckKey(title: "IDLE CUT-OFF", height: 34, size: 10.5) { send("MIXTURE_LEAN", 0) }
                            DeckIconKey(icon: "minus", help: "Lean a little", width: 40, height: 34) { send("MIXTURE_DECR", 0) }
                            DeckIconKey(icon: "plus", help: "Richen a little", width: 40, height: 34) { send("MIXTURE_INCR", 0) }
                            DeckKey(title: "FULL RICH", height: 34, size: 10.5) { send("MIXTURE_RICH", 0) }
                        }
                    }
                }
                HStack(spacing: 5 * s) {
                    DeckKey(title: "FUEL PUMP", on: d?.fsPump1 ?? d?.fuelPump ?? false, height: 40, size: 11.5) {
                        send("FUELSYSTEM_PUMP_TOGGLE", 1)   // the electric pump; the plain toggle is ignored in MSFS 2024
                    }
                    DeckKey(title: "FUEL BOTH", height: 40, size: 11.5) { send("FUEL_SELECTOR_ALL", 0) }
                        .help("Set the fuel selector to both tanks")
                }
            }
        }
    }

    /// 0 off, 1 right, 2 left, 3 both, nil unknown.
    private var mags: Int? {
        guard let l = d?.magLeft, let r = d?.magRight else { return nil }
        return (l ? 2 : 0) + (r ? 1 : 0)
    }

    // MARK: electrical, lights

    private var electrical: some View {
        DeckGlass {
            VStack(alignment: .leading, spacing: 10 * s) {
                HStack {
                    DeckLabel(text: "Electrical")
                    Spacer()
                    if let v = d?.busVolts {
                        Text(String(format: "%.1f V", v)).deckNum(13, .bold)
                            .foregroundStyle(v < 22 && v > 1 ? Deck.amber : Deck.white)
                    }
                }
                HStack(spacing: 5 * s) {
                    DeckKey(title: "BATTERY", on: d?.battery ?? false, height: 50, size: 12) { send("TOGGLE_MASTER_BATTERY", 0) }
                    DeckKey(title: "ALTERNATOR", on: d?.alternator ?? false, height: 50, size: 12) { send("TOGGLE_MASTER_ALTERNATOR", 0) }
                    DeckKey(title: "AVIONICS", on: d?.avionics ?? false, height: 50, size: 12) { send("TOGGLE_AVIONICS_MASTER", 0) }
                }
            }
        }
    }

    private var lights: some View {
        DeckGlass {
            VStack(alignment: .leading, spacing: 10 * s) {
                DeckLabel(text: "Lights and heat")
                HStack(spacing: 5 * s) {
                    DeckKey(title: "BEACON", on: d?.lightBeacon ?? false, height: 44, size: 11) { send("TOGGLE_BEACON_LIGHTS", 0) }
                    DeckKey(title: "NAV", on: d?.lightNav ?? false, height: 44, size: 11) { send("TOGGLE_NAV_LIGHTS", 0) }
                    DeckKey(title: "STROBE", on: d?.lightStrobe ?? false, height: 44, size: 11) { send("STROBES_TOGGLE", 0) }
                    DeckKey(title: "TAXI", on: d?.lightTaxi ?? false, height: 44, size: 11) { send("TOGGLE_TAXI_LIGHTS", 0) }
                    DeckKey(title: "LANDING", on: d?.lightLanding ?? false, height: 44, size: 11) { send("LANDING_LIGHTS_TOGGLE", 0) }
                    DeckKey(title: "PITOT HT", on: d?.pitotHeat ?? false, height: 44, size: 11) { send("PITOT_HEAT_TOGGLE", 0) }
                }
            }
        }
    }

    // MARK: controls

    private var controls: some View {
        DeckGlass {
            HStack(alignment: .top, spacing: 18 * s) {
                // flaps: the detents, the handle where it is, up and down
                VStack(alignment: .leading, spacing: 8 * s) {
                    HStack {
                        DeckLabel(text: "Flaps")
                        Spacer()
                        Text(flapText).deckNum(14, .bold).foregroundStyle(d == nil ? Deck.dim : Deck.white)
                    }
                    FlapScale(index: d?.flapIndex, count: d?.flapPositions ?? 0, fraction: d?.flaps)
                        .frame(height: 30 * s)
                    HStack(spacing: 5 * s) {
                        DeckKey(title: "FLAPS UP", height: 40, size: 11) { send("FLAPS_DECR", 0) }
                        DeckKey(title: "FLAPS DOWN", height: 40, size: 11) { send("FLAPS_INCR", 0) }
                    }
                }
                .frame(maxWidth: .infinity)

                VStack(alignment: .leading, spacing: 8 * s) {
                    HStack {
                        DeckLabel(text: "Elevator trim")
                        Spacer()
                        Text(d.map { String(format: "%+.0f%%", $0.trimElevator * 100) } ?? "–").deckNum(14, .bold)
                            .foregroundStyle(d == nil ? Deck.dim : Deck.white)
                    }
                    DeckBar(fraction: d.map { 0.5 + $0.trimElevator / 2 }, color: Deck.white).frame(height: 30 * s)
                    HStack(spacing: 5 * s) {
                        DeckKey(title: "NOSE DOWN", height: 40, size: 11) { send("ELEV_TRIM_DN", 0) }
                        DeckKey(title: "NOSE UP", height: 40, size: 11) { send("ELEV_TRIM_UP", 0) }
                    }
                }
                .frame(maxWidth: .infinity)

                VStack(alignment: .leading, spacing: 8 * s) {
                    DeckLabel(text: "Ground")
                    DeckKey(title: "PARK BRAKE", on: d?.parkingBrake ?? false, lampColor: Deck.amber, height: 40, size: 11) {
                        send("PARKING_BRAKES", 0)
                    }
                    if d?.gearRetractable == true {
                        DeckKey(title: d.map { $0.gearPct > 0.98 ? "GEAR DOWN" : $0.gearPct < 0.02 ? "GEAR UP" : "GEAR MOVING" } ?? "GEAR",
                                on: d.map { $0.gearPct > 0.98 }, height: 40, size: 11) { send("GEAR_TOGGLE", 0) }
                    }
                    DeckKey(title: "PAUSE", height: 40, size: 11) { send("PAUSE_TOGGLE", 0) }
                }
                .frame(width: 170 * s)
            }
        }
    }

    private var flapText: String {
        guard let d else { return "–" }
        if d.flapPositions > 0 { return d.flapIndex == 0 ? "UP" : "\(d.flapIndex) of \(d.flapPositions)" }
        return String(format: "%.0f%%", d.flaps * 100)
    }
}

/// The key's START position: crank while held, back to BOTH on release, like the real spring-loaded key.
private struct CrankKey: View {
    let cranking: Bool
    let set: (Bool) -> Void
    @State private var held = false
    @Environment(\.deckScale) private var s

    var body: some View {
        Text("START")
            .deckSys(12, .bold).tracking(0.4)
            .foregroundStyle(held || cranking ? Deck.glass : Deck.white)
            .frame(maxWidth: .infinity, minHeight: 40 * s)
            .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(held || cranking ? Deck.amber : Deck.plate))
            .overlay(RoundedRectangle(cornerRadius: 5, style: .continuous).strokeBorder(Color.white.opacity(0.06)))
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { _ in if !held { held = true; set(true) } }
                .onEnded { _ in held = false; set(false) })
            .help("Hold to crank the engine; let go when it catches")
            .accessibilityLabel("Start, hold to crank")
            .accessibilityAddTraits(.isButton)
    }
}

/// Flap detents as ticks, the handle as a filled bar up to where the flaps are.
private struct FlapScale: View {
    let index: Int?
    let count: Int
    let fraction: Double?
    var body: some View {
        Canvas { c, size in
            let y = size.height / 2
            var track = Path(); track.move(to: CGPoint(x: 0, y: y)); track.addLine(to: CGPoint(x: size.width, y: y))
            c.stroke(track, with: .color(Deck.rule), lineWidth: 4)
            if count > 0 {
                for i in 0...count {
                    let x = size.width * CGFloat(i) / CGFloat(count)
                    var t = Path(); t.move(to: CGPoint(x: x, y: y - 8)); t.addLine(to: CGPoint(x: x, y: y + 8))
                    c.stroke(t, with: .color(Deck.label), lineWidth: 1.5)
                }
            }
            if let f = fraction {
                let x = size.width * CGFloat(min(1, max(0, f)))
                var fill = Path(); fill.move(to: CGPoint(x: 0, y: y)); fill.addLine(to: CGPoint(x: x, y: y))
                c.stroke(fill, with: .color(Deck.white), style: StrokeStyle(lineWidth: 4, lineCap: .round))
                c.fill(Path(ellipseIn: CGRect(x: x - 6, y: y - 6, width: 12, height: 12)), with: .color(Deck.white))
            }
        }
        .accessibilityElement()
        .accessibilityLabel("Flaps")
        .accessibilityValue(index.map { "\($0) of \(count)" } ?? "no data")
    }
}
