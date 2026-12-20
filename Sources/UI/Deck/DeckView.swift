import MapKit
import SwiftUI

/// The flight deck: a glass-cockpit display for a second screen. Radios and navigation along the top, the
/// autopilot's modes under them, the moving map with a standby attitude, engine and systems beside it, and the
/// autopilot controller along the bottom. Every key and knob sends its event to MSFS on the PC.
struct DeckView<Settings: View>: View {
    let d: SimData?
    /// The newest packet, read every frame for the instruments that move (the attitude, the compass).
    let fast: () -> SimData?
    let status: DeckStatus
    let trail: DeckTrail
    let send: (String, Int) -> Void
    /// The aircraft profile id, for the EFB's checklist.
    var aircraft: String = ""
    var openWindow: (() -> Void)? = nil
    /// Back to the Play page's game shelf (nil in the separate deck window).
    var onGames: (() -> Void)? = nil
    @ViewBuilder let settings: () -> Settings

    var body: some View {
        // everything grows with the window: 1 on a 1400×860 window, up to 1.7 on a big second screen
        GeometryReader { g in
            let sc = min(1.7, max(0.82, min(g.size.width / 1400, g.size.height / 860)))
            DeckBoard(d: d, fast: fast, status: status, trail: trail, send: send, aircraft: aircraft, openWindow: openWindow, onGames: onGames, settings: settings)
                .environment(\.deckScale, sc)
        }
    }
}

private struct DeckBoard<Settings: View>: View {
    let d: SimData?
    let fast: () -> SimData?
    let status: DeckStatus
    let trail: DeckTrail
    let send: (String, Int) -> Void
    let aircraft: String
    var openWindow: (() -> Void)?
    var onGames: (() -> Void)?
    let settings: () -> Settings

    @Environment(\.deckScale) private var s
    @AppStorage("trim.deck.main") private var mainPref = "map"
    @State private var showSettings = false
    @State private var apWasOn = false
    @State private var apOffAt = 0.0
    @State private var hdgPending: (value: Int, until: Double)?
    @State private var altPending: (value: Int, until: Double)?

    var body: some View {
        VStack(spacing: 8 * s) {
            topBar
            modeBar
            // drag the divider to give the map or the instruments more room
            HSplitView {
                Group {
                    if main == .efb {
                        DeckEFB(d: live ?? d, aircraft: aircraft)
                    } else if main == .panel {
                        DeckPanel(d: live, send: send)
                            .overlay { if !status.live { resting } }
                    } else if main == .map {
                        DeckMap(d: d, live: status.live, status: status.text, trail: trail, send: send)
                    } else {
                        DeckPFD(fast: fast, note: hasPosition || !status.live ? nil
                                : "The map starts once the PC sends the aircraft's position.")
                            .overlay {
                                if !status.live { resting }
                            }
                    }
                }
                .frame(minWidth: 560 * s, idealWidth: 1000 * s, maxWidth: .infinity, maxHeight: .infinity)
                .layoutPriority(1)
                .padding(.trailing, 4 * s)

                // the column always fits its height: the attitude and compass take whatever room is left
                // after the engine and systems; widen it and they sit side by side instead of growing taller
                GeometryReader { g in
                    let wide = g.size.width > 560 * s
                    let flight = main != .pfd
                    Group {
                        if wide {
                            HStack(alignment: .top, spacing: 8 * s) {
                                if flight {
                                    VStack(spacing: 8 * s) {
                                        DeckADI(fast: fast).frame(minHeight: 150 * s, maxHeight: .infinity)
                                        DeckHSI(fast: fast).frame(minHeight: 150 * s, maxHeight: .infinity)
                                    }
                                }
                                VStack(spacing: 8 * s) {
                                    engine
                                    if main != .panel { systems }
                                    Spacer(minLength: 0)
                                }
                                .frame(width: flight ? min(g.size.width * 0.46, 380 * s) : nil)
                            }
                        } else {
                            VStack(spacing: 8 * s) {
                                if flight {
                                    DeckADI(fast: fast).frame(minHeight: 120 * s, maxHeight: .infinity)
                                    DeckHSI(fast: fast, arc: true).frame(minHeight: 100 * s, maxHeight: .infinity)
                                }
                                engine.fixedSize(horizontal: false, vertical: true)
                                if main != .panel { systems.fixedSize(horizontal: false, vertical: true) }
                                if !flight { Spacer(minLength: 0) }
                            }
                        }
                    }
                    .frame(width: g.size.width, height: g.size.height, alignment: .top)
                }
                .padding(.leading, 4 * s)
                .frame(minWidth: 300 * s, idealWidth: 360 * s, maxWidth: 1000 * s, maxHeight: .infinity)
            }
            controller
        }
        .padding(10 * s)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Deck.bezel)
        .clipped()
        .onChange(of: live?.autopilot) { old, new in
            if old == true && new == false { apOffAt = Date.timeIntervalSinceReferenceDate }
        }
        .onChange(of: positionKey) { _, _ in
            if let d, status.live, let la = d.lat, let lo = d.lon, !(la == 0 && lo == 0) {
                trail.add(CLLocationCoordinate2D(latitude: la, longitude: lo))
            }
        }
    }

    /// No flight to show: one calm line in the middle instead of empty instruments.
    private var resting: some View {
        VStack(spacing: 10 * s) {
            Image(systemName: status.paused ? "pause.circle" : "antenna.radiowaves.left.and.right")
                .deckSys(30, .light).foregroundStyle(Deck.label)
            Text(status.text).deckSys(14).foregroundStyle(Deck.white)
                .multilineTextAlignment(.center).frame(maxWidth: 420 * s)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(18 * s)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Color.black.opacity(0.8)))
    }

    private var briefing: Bool { !status.live && status.paused && (d?.route?.count ?? 0) > 1 }

    private var hasPosition: Bool {
        guard let d = live, d.flying != false, let la = d.lat, let lo = d.lon else { return false }
        return abs(la) > 0.01 || abs(lo) > 0.01
    }
    private enum Main { case map, pfd, panel, efb }
    /// What the big display shows: the map needs a position, so without one it falls back to the PFD.
    private var main: Main {
        // in MSFS's menus with a mission picked, the map briefs it
        if briefing && mainPref != "panel" && mainPref != "efb" { return .map }
        switch mainPref {
        case "panel": return .panel
        case "efb": return .efb
        case "map" where hasPosition: return .map
        default: return .pfd
        }
    }

    private var positionKey: Double { (d?.lat ?? 0) * 1000 + (d?.lon ?? 0) }
    private var live: SimData? { status.live ? d : nil }

    // MARK: - top: NAV1, navigation data, COM1, transponder

    private var topBar: some View {
        HStack(spacing: 0) {
            radio("NAV1", active: deckFreq(live?.nav1, digits: 2), standby: deckFreq(live?.nav1Stby, digits: 2), swap: "NAV1_RADIO_SWAP")
            Spacer(minLength: 16)
            HStack(spacing: 26 * s) {
                field("GS", live.map { String(format: "%.0f", $0.groundKt) }, "KT")
                field("TRK", live?.track.map { String(format: "%03.0f°", $0) }, "")
                field("TAS", live.map { String(format: "%.0f", $0.tas) }, "KT")
                if let d = live, !d.onGround, d.aglFt < 2500 {
                    field("AGL", String(format: "%.0f", (d.aglFt / 10).rounded() * 10), "FT")
                }
                field("FUEL ETE", endurance, "")
                field("DEST ETE", deckTime(live?.destETE), "")
            }
            Spacer(minLength: 16)
            radio("COM1", active: deckFreq(live?.com1, digits: 3), standby: deckFreq(live?.com1Stby, digits: 3), swap: "COM_STBY_RADIO_SWAP")
            Rectangle().fill(Deck.rule).frame(width: 1, height: 30 * s).padding(.horizontal, 14 * s)
            VStack(alignment: .leading, spacing: 2) {
                DeckLabel(text: "XPDR")
                Text(live?.xpdr.map { String(format: "%04d", $0) } ?? "–")
                    .deckNum(16, .bold)
                    .foregroundStyle(live?.xpdr == nil ? Deck.dim : xpdrColor)
            }
        }
        .padding(.horizontal, 14 * s).padding(.vertical, 8 * s)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Deck.glass))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Deck.rule))
    }

    private var xpdrColor: Color {
        switch live?.xpdr { case 7500, 7600, 7700: Deck.red; default: Deck.white }
    }

    private var endurance: String? {
        guard let d = live, let ff = d.fuelFlow, ff > 0.5 else { return nil }
        return deckTime(d.fuelGal / ff * 3600)
    }

    private func radio(_ name: String, active: String?, standby: String?, swap: String) -> some View {
        HStack(alignment: .center, spacing: 10) {
            DeckLabel(text: name)
            Text(active ?? "–").deckNum(17, .bold).foregroundStyle(active == nil ? Deck.dim : Deck.white)
            DeckIconKey(icon: "arrow.left.arrow.right", help: "Swap \(name) active and standby", width: 28, height: 22) { send(swap, 0) }
                .disabled(active == nil)
            Text(standby ?? "–").deckNum(17, .semibold).foregroundStyle(standby == nil ? Deck.dim : Deck.cyan)
        }
    }

    private func field(_ label: String, _ value: String?, _ unit: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            DeckLabel(text: label)
            HStack(alignment: .firstTextBaseline, spacing: 2) {
                Text(value ?? "–").deckNum(16, .bold).foregroundStyle(value == nil ? Deck.dim : Deck.white)
                if !unit.isEmpty { Text(unit).deckSys(9.5, .bold).foregroundStyle(Deck.label) }
            }
        }
    }

    // MARK: - mode bar: what the autopilot is doing

    private var lateral: String? {
        guard let d = live else { return nil }
        if d.apApproach { return "APR" }
        if d.apNav { return d.gpsPlan ? "GPS" : "NAV" }
        if d.apHeading { return "HDG" }
        return d.autopilot ? "ROL" : nil
    }

    private var vertical: (mode: String, target: String?)? {
        guard let d = live else { return nil }
        if d.apAltitude { return ("ALT", d.apAltitudeSet > 0 ? String(format: "%.0fFT", d.apAltitudeSet) : nil) }
        if d.apVS { return ("VS", String(format: "%+.0fFPM", d.apVSSet)) }
        if d.apFLC { return ("FLC", String(format: "%.0fKT", d.apSpeedSet)) }
        return d.autopilot ? ("PIT", nil) : nil
    }

    private var modeBar: some View {
        HStack(spacing: 0) {
            HStack(spacing: 0) {
                modeCell(lateral, color: Deck.green).frame(width: 96 * s)
                divider
                HStack(spacing: 10) {
                    Text("AP").foregroundStyle(live?.autopilot == true ? Deck.green : Deck.dim)
                    Text("YD").foregroundStyle(live?.apYawDamper == true ? Deck.green : Deck.dim)
                }
                .deckSys(14, .heavy).tracking(0.6)
                .frame(width: 96 * s)
                divider
                HStack(spacing: 10) {
                    Text(vertical?.mode ?? "–").foregroundStyle(vertical == nil ? Deck.dim : Deck.green)
                    if let t = vertical?.target { Text(t).foregroundStyle(Deck.cyan) }
                }
                .deckNum(14, .heavy)
                .frame(minWidth: 150 * s)
            }
            .padding(.vertical, 6 * s)
            .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Deck.glass))
            .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Deck.rule))

            HStack(spacing: 4 * s) {
                viewChip("MAP", on: main == .map, enabled: hasPosition || briefing) { mainPref = "map" }
                viewChip("PFD", on: main == .pfd, enabled: true) { mainPref = "pfd" }
                viewChip("PANEL", on: main == .panel, enabled: true) { mainPref = "panel" }
                viewChip("EFB", on: main == .efb, enabled: true) { mainPref = "efb" }
            }
            .padding(.leading, 10 * s)

            cautions.padding(.leading, 14 * s)

            Spacer(minLength: 12)

            HStack(spacing: 16 * s) {
                if let n = status.note {
                    Text(n).deckSys(11.5, .medium).foregroundStyle(Deck.amber).lineLimit(1)
                }
                lamp(status.live ? "\(status.sim) \(status.perSecond)/s" : status.paused ? "\(status.sim) paused" : "No data", on: status.live)
                lamp(status.stick, on: status.stickOn)
                lamp(status.force, on: status.forceOn)
            }
            .padding(.trailing, 12)

            if let onGames {
                DeckIconKey(icon: "square.grid.2x2", help: "Games: start MSFS or DCS on the PC", width: 32, height: 28) { onGames() }
            }
            DeckIconKey(icon: "slider.horizontal.3", help: "Feel and stick settings", width: 32, height: 28) { showSettings.toggle() }
                .popover(isPresented: $showSettings, arrowEdge: .bottom) {
                    settings().frame(width: 340, height: 560)
                }
            if let openWindow {
                DeckIconKey(icon: "macwindow.on.rectangle", help: "Open the flight deck in its own window, for a second screen",
                            width: 32, height: 28, action: openWindow)
                    .padding(.leading, 6)
            }
        }
    }

    // MARK: - cautions: what a pilot must not miss, loudest first

    private struct Caution: Identifiable { let id: String; let warning: Bool; let help: String }

    private var cautionList: [Caution] {
        guard let d = live else { return [] }
        var c: [Caution] = []
        let airborne = !d.onGround
        if d.stallWarning { c.append(.init(id: "STALL", warning: true, help: "The stall warning is sounding: lower the nose, add power")) }
        if d.overspeed { c.append(.init(id: "OVERSPEED", warning: true, help: "Past the aircraft's maximum speed")) }
        if airborne && ((d.aglFt < 1000 && d.vs < -2000) || (d.aglFt < 500 && d.vs < -1200)) {
            c.append(.init(id: "PULL UP", warning: true, help: "Sinking fast close to the ground"))
        } else if airborne && d.aglFt < 2500 && d.vs < -3000 {
            c.append(.init(id: "SINK RATE", warning: false, help: "Descending fast below 2,500 ft above the ground"))
        }
        if airborne && d.gearPct < 0.98 && d.aglFt < 1000 && d.vs < -300 && d.ias < 250 {
            c.append(.init(id: "GEAR", warning: false, help: "Low, slow and descending with the gear not down"))
        }
        if let cap = d.fuelCap, cap > 0, d.fuelGal / cap < 0.15 {
            c.append(.init(id: "LOW FUEL", warning: false, help: "Less than 15% fuel left"))
        } else if let ff = d.fuelFlow, ff > 0.5, d.fuelGal / ff < 1.0 / 3 {
            c.append(.init(id: "LOW FUEL", warning: false, help: "Less than 20 minutes of fuel at this burn"))
        }
        if d.parkingBrake && d.groundKt > 5 { c.append(.init(id: "PARK BRK", warning: false, help: "Moving with the parking brake set")) }
        if Date.timeIntervalSinceReferenceDate - apOffAt < 6 && !d.autopilot {
            c.append(.init(id: "AP OFF", warning: false, help: "The autopilot just disconnected"))
        }
        return c
    }

    private var cautions: some View {
        HStack(spacing: 5 * s) {
            ForEach(cautionList) { c in
                Text(c.id)
                    .deckSys(11.5, .heavy).tracking(0.8)
                    .foregroundStyle(c.warning ? Color.white : Color.black)
                    .padding(.horizontal, 10 * s).padding(.vertical, 6 * s)
                    .background(RoundedRectangle(cornerRadius: 4, style: .continuous).fill(c.warning ? Deck.red : Deck.amber))
                    .modifier(Blink(on: c.warning))
                    .help(c.help)
                    .transition(.scale(scale: 0.8).combined(with: .opacity))
            }
        }
        .animation(.easeOut(duration: 0.18), value: cautionList.map(\.id))
        .accessibilityElement(children: .combine)
        .accessibilityLabel(cautionList.isEmpty ? "No cautions" : "Cautions: " + cautionList.map(\.id).joined(separator: ", "))
    }

    private func viewChip(_ t: String, on: Bool, enabled: Bool, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(t).deckSys(11.5, .heavy).tracking(0.8)
                .foregroundStyle(on ? Deck.glass : enabled ? Deck.white : Deck.dim)
                .padding(.horizontal, 12 * s).padding(.vertical, 7 * s)
                .background(RoundedRectangle(cornerRadius: 5, style: .continuous).fill(on ? Deck.cyan : Deck.plate))
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .help(t == "MAP" ? (enabled ? "Moving map in the big display" : "The map needs the aircraft's position from the PC")
              : t == "PFD" ? "Big attitude and compass in the big display"
              : t == "PANEL" ? "The aircraft's switches: start-up, electrical, lights, flaps, trim"
              : "Fuel and payload, weather, checklists")
    }

    private var divider: some View { Rectangle().fill(Deck.rule).frame(width: 1, height: 20) }

    private func modeCell(_ t: String?, color: Color) -> some View {
        Text(t ?? "–").deckSys(14, .heavy).tracking(0.6)
            .foregroundStyle(t == nil ? Deck.dim : color)
    }

    private func lamp(_ text: String, on: Bool) -> some View {
        HStack(spacing: 6) {
            Circle().fill(on ? Deck.green : Deck.dim).frame(width: 6, height: 6)
            Text(text).deckSys(11.5, .medium).foregroundStyle(on ? Deck.white : Deck.label).lineLimit(1)
        }
    }

    // MARK: - engine and fuel

    /// The engine numbers move fast (N1, fuel flow), so they read the newest packet 30 times a second.
    private var engine: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30)) { _ in
            engineBlock(status.live ? fast() : nil)
        }
    }

    private func engineBlock(_ live: SimData?) -> some View {
        let fuelLow: Bool = {
            guard let d = live, let cap = d.fuelCap, cap > 0 else { return false }
            return d.fuelGal / cap < 0.15
        }()
        return DeckGlass {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    DeckLabel(text: "Engine")
                    Spacer()
                    if let t = live?.title, !t.isEmpty {
                        Text(t).deckSys(10.5, .medium).foregroundStyle(Deck.label).lineLimit(1)
                    }
                }
                if let d = live, d.engines.count > 1 {
                    engineTable(d.engines)
                } else {
                HStack(alignment: .top, spacing: 16) {
                    if let d = live, d.n1 > 0.5 {
                        gauge("N1", String(format: "%.1f", d.n1), "%", d.n1 / 110, color: d.n1 > 102 ? Deck.red : Deck.white)
                    } else {
                        gauge("RPM", live.map { String(format: "%.0f", $0.rpm) }, "", nil)
                    }
                    gauge("THR", live.map { String(format: "%.0f", $0.throttle * 100) }, "%", live?.throttle)
                }
                }
                gauge("FUEL", live.map { String(format: "%.0f", $0.fuelGal) }, "GAL",
                      live.flatMap { d in d.fuelCap.map { d.fuelGal / max(1, $0) } },
                      color: fuelLow ? Deck.amber : Deck.white)
                DeckRow(label: (live?.engines.count ?? 0) > 1 ? "Total flow" : "Fuel flow",
                        value: live?.fuelFlow.map { String(format: $0 < 100 ? "%.1f" : "%.0f", $0) }, unit: "GPH")
                if (live?.engines.count ?? 0) <= 1 {
                    HStack(spacing: 14) {
                        DeckRow(label: "Oil T", value: live?.oilT.map { String(format: "%.0f", $0) }, unit: "°F")
                        DeckRow(label: "Oil P", value: live?.oilP.map { String(format: "%.0f", $0) }, unit: "PSI")
                    }
                }
            }
        }
    }


    /// Twins and quads: one column per engine, side by side, so one lagging behind the others stands out (amber).
    private func engineTable(_ e: [SimEngine]) -> some View {
        let turbine = e.contains { ($0.n1 ?? 0) > 0.5 }
        let power: [Double?] = e.map { turbine ? $0.n1 : $0.rpm }
        let top = power.compactMap { $0 }.max() ?? 0
        func lag(_ v: Double?) -> Bool { guard let v, top > 1 else { return false }; return v < top * (turbine ? 0.95 : 0.93) }
        func num(_ v: Double?, _ f: String) -> String { v.map { String(format: f, $0) } ?? "–" }
        return Grid(alignment: .trailing, horizontalSpacing: 10 * s, verticalSpacing: 5 * s) {
            GridRow {
                Color.clear.frame(width: 1, height: 1).gridColumnAlignment(.leading)
                ForEach(e.indices, id: \.self) { i in DeckLabel(text: "Eng \(i + 1)") }
            }
            GridRow {
                DeckLabel(text: turbine ? "N1 %" : "RPM").gridColumnAlignment(.leading)
                ForEach(e.indices, id: \.self) { i in
                    VStack(alignment: .trailing, spacing: 2 * s) {
                        Text(num(power[i], turbine ? "%.1f" : "%.0f")).deckNum(15)
                            .foregroundStyle(lag(power[i]) ? Deck.amber : Deck.white)
                        DeckBar(fraction: power[i].map { turbine ? $0 / 110 : $0 / max(top * 1.15, 1) },
                                color: lag(power[i]) ? Deck.amber : Deck.white)
                    }
                }
            }
            row("THR %", e.map { num($0.throttle.map { $0 * 100 }, "%.0f") })
            row("FF GPH", e.map { num($0.fuelFlow, "%.0f") })
            row("OIL °F", e.map { num($0.oilT, "%.0f") })
            row("OIL PSI", e.map { num($0.oilP, "%.0f") })
        }
    }

    private func row(_ label: String, _ values: [String]) -> some View {
        GridRow {
            DeckLabel(text: label).gridColumnAlignment(.leading)
            ForEach(values.indices, id: \.self) { i in
                Text(values[i]).deckNum(13.5).foregroundStyle(values[i] == "–" ? Deck.dim : Deck.white)
            }
        }
    }

    private func gauge(_ label: String, _ value: String?, _ unit: String, _ fraction: Double?, color: Color = Deck.white) -> some View {
        VStack(spacing: 3) {
            DeckRow(label: label, value: value, unit: unit, color: color)
            DeckBar(fraction: fraction, color: color)
        }
    }

    // MARK: - systems: gear, flaps, trim, brake, lights

    private var systems: some View {
        DeckGlass {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .center, spacing: 14) {
                    gearLights
                    VStack(alignment: .leading, spacing: 6) {
                        DeckLabel(text: "Gear")
                        DeckKey(title: gearText, height: 28, size: 11.5) { send("GEAR_TOGGLE", 0) }
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            DeckLabel(text: "Flaps")
                            Spacer()
                            Text(flapText).deckNum(13, .bold).foregroundStyle(live == nil ? Deck.dim : Deck.white)
                        }
                        HStack(spacing: 4) {
                            DeckIconKey(icon: "chevron.up", help: "Flaps up", width: 36, height: 28) { send("FLAPS_DECR", 0) }
                            DeckIconKey(icon: "chevron.down", help: "Flaps down", width: 36, height: 28) { send("FLAPS_INCR", 0) }
                        }
                    }
                }
                HStack(alignment: .center, spacing: 10) {
                    DeckLabel(text: "Trim")
                    trimScale
                    DeckIconKey(icon: "arrow.down", help: "Nose down trim") { send("ELEV_TRIM_DN", 0) }
                    DeckIconKey(icon: "arrow.up", help: "Nose up trim") { send("ELEV_TRIM_UP", 0) }
                }
                HStack(spacing: 5) {
                    DeckKey(title: "NAV", on: live?.lightNav ?? false, height: 34, size: 10.5) { send("TOGGLE_NAV_LIGHTS", 0) }
                    DeckKey(title: "BCN", on: live?.lightBeacon ?? false, height: 34, size: 10.5) { send("TOGGLE_BEACON_LIGHTS", 0) }
                    DeckKey(title: "STRB", on: live?.lightStrobe ?? false, height: 34, size: 10.5) { send("STROBES_TOGGLE", 0) }
                    DeckKey(title: "LAND", on: live?.lightLanding ?? false, height: 34, size: 10.5) { send("LANDING_LIGHTS_TOGGLE", 0) }
                    DeckKey(title: "TAXI", on: live?.lightTaxi ?? false, height: 34, size: 10.5) { send("TOGGLE_TAXI_LIGHTS", 0) }
                }
                HStack(spacing: 5) {
                    DeckKey(title: "PARK BRK", on: live?.parkingBrake ?? false, lampColor: Deck.amber, height: 34, size: 10.5) {
                        send("PARKING_BRAKES", 0)
                    }
                    DeckKey(title: "PAUSE", height: 34, size: 10.5) { send("PAUSE_TOGGLE", 0) }
                }
            }
        }
        .disabled(live == nil)
    }

    private var gearText: String {
        guard let d = live else { return "GEAR" }
        return d.gearPct > 0.98 ? "DOWN" : d.gearPct < 0.02 ? "UP" : "MOVING"
    }

    private var flapText: String {
        guard let d = live else { return "–" }
        if d.flapPositions > 0 { return d.flapIndex == 0 ? "UP" : "\(d.flapIndex)/\(d.flapPositions)" }
        return String(format: "%.0f%%", d.flaps * 100)
    }

    /// Three gear lamps: green down and locked, red moving, dark up.
    private var gearLights: some View {
        let pct = live?.gearPct
        let col: Color = pct == nil ? Deck.dim.opacity(0.4) : pct! > 0.98 ? Deck.green : pct! < 0.02 ? Deck.dim.opacity(0.4) : Deck.red
        return VStack(spacing: 5) {
            lampSquare(col)
            HStack(spacing: 12) { lampSquare(col); lampSquare(col) }
        }
        .accessibilityElement()
        .accessibilityLabel("Gear \(gearText.lowercased())")
    }

    private func lampSquare(_ c: Color) -> some View {
        RoundedRectangle(cornerRadius: 2).fill(c).frame(width: 13 * s, height: 13 * s)
            .shadow(color: c == Deck.green || c == Deck.red ? c.opacity(0.7) : .clear, radius: 3)
    }

    private var trimScale: some View {
        GeometryReader { g in
            let t = min(1, max(-1, live?.trimElevator ?? 0))
            ZStack(alignment: .leading) {
                Capsule().fill(Deck.rule).frame(height: 4)
                Rectangle().fill(Deck.label).frame(width: 1.5, height: 10).offset(x: g.size.width / 2 - 0.75)
                if live != nil {
                    Triangle().fill(Deck.white).frame(width: 10, height: 8)
                        .rotationEffect(.degrees(180))
                        .offset(x: g.size.width * (0.5 + t / 2) - 5, y: 8)
                }
            }
            .frame(maxHeight: .infinity)
        }
        .frame(height: 24)
        .accessibilityElement()
        .accessibilityLabel("Elevator trim")
        .accessibilityValue(live.map { String(format: "%.0f percent", $0.trimElevator * 100) } ?? "no data")
    }

    // MARK: - the autopilot controller

    private var controller: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 14) { apKeys; knobs }
            VStack(spacing: 8) { apKeys; knobs }
        }
        .padding(10 * s)
        .background(RoundedRectangle(cornerRadius: 7, style: .continuous).fill(Color(hex: 0x15191C)))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Deck.rule))
        .disabled(live == nil)
    }

    private var apKeys: some View {
        HStack(spacing: 5) {
            DeckKey(title: "AP", on: live?.autopilot ?? false) { send("AP_MASTER", 0) }.frame(width: 50 * s)
            DeckKey(title: "YD", on: live?.apYawDamper ?? false) { send("YAW_DAMPER_TOGGLE", 0) }.frame(width: 50 * s)
            Spacer().frame(width: 8 * s)
            DeckKey(title: "HDG", on: live?.apHeading ?? false) { send("AP_HDG_HOLD", 0) }.frame(width: 50 * s)
            DeckKey(title: "NAV", on: live?.apNav ?? false) { send("AP_NAV1_HOLD", 0) }.frame(width: 50 * s)
            DeckKey(title: "APR", on: live?.apApproach ?? false) { send("AP_APR_HOLD", 0) }.frame(width: 50 * s)
            Spacer().frame(width: 8 * s)
            DeckKey(title: "ALT", on: live?.apAltitude ?? false) { send("AP_ALT_HOLD", 0) }.frame(width: 50 * s)
            DeckKey(title: "VS", on: live?.apVS ?? false) { send("AP_VS_HOLD", 0) }.frame(width: 50 * s)
            DeckKey(title: "FLC", on: live?.apFLC ?? false) { send("FLIGHT_LEVEL_CHANGE", 0) }.frame(width: 50 * s)
        }
    }

    private var shownHeading: Int? {
        let now = Date.timeIntervalSinceReferenceDate
        return hdgPending.flatMap { now < $0.until ? $0.value : nil } ?? live.map { Int($0.apHeadingBug.rounded()) % 360 }
    }
    private var shownAltitude: Int? {
        let now = Date.timeIntervalSinceReferenceDate
        return altPending.flatMap { now < $0.until ? $0.value : nil } ?? live.map { Int($0.apAltitudeSet.rounded()) }
    }

    private var knobs: some View {
        HStack(spacing: 8) {
            DeckKnob(label: "HDG", value: shownHeading.map { String(format: "%03d°", $0 == 0 ? 360 : $0) },
                     extra: ("SYNC", { if let h = live?.heading { setHeading(Int(h.rounded())) } })) { n, big in
                // read the value when the knob turns, not when it was drawn: a fast scroll builds on itself
                guard let base = shownHeading else { return }
                setHeading(base + n * (big ? 10 : 1))
            }
            DeckKnob(label: "ALT", value: shownAltitude.map { String($0) }, unit: "FT") { n, big in
                guard let base = shownAltitude else { return }
                let step = big ? 1000 : 100
                let v = min(60000, max(0, (base / 100) * 100 + n * step))
                altPending = (v, Date.timeIntervalSinceReferenceDate + 1.5)
                send("AP_ALT_VAR_SET_ENGLISH", v)
            }
            DeckKnob(label: "VS", value: live.map { String(format: "%+.0f", $0.apVSSet) }, unit: "FPM") { n, _ in
                for _ in 0..<min(abs(n), 10) { send(n > 0 ? "AP_VS_VAR_INC" : "AP_VS_VAR_DEC", 0) }
            }
            DeckKnob(label: "SPD", value: live.map { String(format: "%.0f", $0.apSpeedSet) }, unit: "KT") { n, big in
                for _ in 0..<min(abs(n) * (big ? 5 : 1), 20) { send(n > 0 ? "AP_SPD_VAR_INC" : "AP_SPD_VAR_DEC", 0) }
            }
        }
        .frame(minWidth: 470 * s)
    }

    private func setHeading(_ v: Int) {
        let h = ((v % 360) + 360) % 360
        hdgPending = (h, Date.timeIntervalSinceReferenceDate + 1.5)
        send("HEADING_BUG_SET", h == 0 ? 360 : h)
    }
}

/// Warnings blink, like a master warning light, until they clear.
private struct Blink: ViewModifier {
    let on: Bool
    func body(content: Content) -> some View {
        if on {
            TimelineView(.periodic(from: .now, by: 0.45)) { tl in
                content.opacity(Int(tl.date.timeIntervalSinceReferenceDate / 0.45) % 2 == 0 ? 1 : 0.35)
            }
        } else {
            content
        }
    }
}
