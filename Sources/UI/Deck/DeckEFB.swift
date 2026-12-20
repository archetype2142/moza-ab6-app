import SwiftUI

/// The deck's EFB: fuel and payload (set from here), weight and balance, weather at the aircraft, and a checklist
/// for the aircraft profile in use.
struct DeckEFB: View {
    let d: SimData?
    /// AircraftProfile id ("c172", "pc12"…), for the checklist.
    let aircraft: String
    var efb = EFBState.shared
    @AppStorage("trim.deck.efbTab") private var tab = "load"
    @Environment(\.deckScale) private var s

    var body: some View {
        VStack(spacing: 10 * s) {
            HStack(spacing: 4 * s) {
                chip("AIRPORTS", "apt")
                chip("PERFORMANCE", "perf")
                chip("FUEL & LOAD", "load")
                chip("WEATHER", "wx")
                chip("CHECKLIST", "list")
                chip("NOTES", "notes")
                Spacer()
                if !efb.fresh && !["list", "notes"].contains(tab) {
                    Text("Waiting for the PC's EFB data…").deckSys(11).foregroundStyle(Deck.label)
                }
            }
            ScrollView(.vertical, showsIndicators: false) {
                switch tab {
                case "wx": WeatherPage(d: d, efb: efb)
                case "list": ChecklistPage(aircraft: aircraft)
                case "apt": AirportsPage(d: d, efb: efb, glideRatio: glideRatio)
                case "perf": PerformancePage(d: d, efb: efb, glideRatio: glideRatio)
                case "notes": NotesPage()
                default: LoadPage(efb: efb)
                }
            }
        }
        .padding(10 * s)
        .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(Deck.bezel))
    }

    /// Rough best-glide ratio for the profile (0: not a glider, e.g. a fighter).
    private var glideRatio: Double {
        switch aircraft {
        case "c172": return 9
        case "da40": return 10
        case "pc12": return 11
        case "sf50": return 12
        case "c408": return 9
        case "fa18": return 0
        default:
            switch efb.facts.engineType {
            case 0: return 9
            case 5: return 11
            case 2: return 30
            default: return 0
            }
        }
    }

    private func chip(_ title: String, _ key: String) -> some View {
        Button { tab = key } label: {
            Text(title).deckSys(11, .bold).tracking(0.6)
                .foregroundStyle(tab == key ? Color.black : Deck.white)
                .padding(.horizontal, 12 * s).padding(.vertical, 6 * s)
                .background(RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .fill(tab == key ? Deck.cyan : Deck.plate))
        }
        .buttonStyle(.plain)
    }
}

// MARK: - fuel and load

private struct LoadPage: View {
    var efb: EFBState
    @State private var drafts: [String: Double] = [:]
    @Environment(\.deckScale) private var s

    var body: some View {
        VStack(spacing: 10 * s) {
            DeckGlass {
                VStack(alignment: .leading, spacing: 10 * s) {
                    HStack(alignment: .firstTextBaseline) {
                        DeckLabel(text: "Fuel")
                        Spacer()
                        Text(String(format: "%.0f / %.0f gal", efb.fuelGallons, efb.fuelCapacity))
                            .deckNum(15).foregroundStyle(Deck.white)
                        if let lb = efb.fuelLb { Text(String(format: "%.0f lb", lb)).deckNum(12).foregroundStyle(Deck.label) }
                    }
                    HStack(spacing: 6 * s) {
                        ForEach([(1.0, "FULL"), (0.75, "¾"), (0.5, "½"), (0.25, "¼")], id: \.1) { share, title in
                            DeckKey(title: title, height: 30, size: 11.5) { efb.fillAll(share) }
                                .disabled(efb.tanks.isEmpty)
                        }
                    }
                    if efb.tanks.isEmpty {
                        Text("No tanks reported yet.").deckSys(11.5).foregroundStyle(Deck.label)
                    }
                    ForEach(efb.tanks) { t in tankRow(t) }
                }
            }
            DeckGlass {
                VStack(alignment: .leading, spacing: 10 * s) {
                    HStack {
                        DeckLabel(text: "Payload")
                        Spacer()
                        Text(String(format: "%.0f lb", efb.payloadLb)).deckNum(15).foregroundStyle(Deck.white)
                    }
                    if efb.stations.isEmpty {
                        Text("This aircraft reports no payload stations.").deckSys(11.5).foregroundStyle(Deck.label)
                    }
                    ForEach(efb.stations) { st in stationRow(st) }
                }
            }
            DeckGlass { weights }
        }
    }

    private func tankRow(_ t: EFBTank) -> some View {
        let value = drafts[t.key] ?? t.gallons
        return VStack(alignment: .leading, spacing: 4 * s) {
            HStack {
                Text(t.name).deckSys(12.5, .medium).foregroundStyle(Deck.white)
                Spacer()
                Text(String(format: "%.1f / %.0f gal", value, t.capacity)).deckNum(12.5).foregroundStyle(Deck.cyan)
            }
            Slider(value: Binding(get: { value }, set: { drafts[t.key] = $0 }), in: 0...max(1, t.capacity)) { editing in
                if !editing, let v = drafts[t.key] {
                    efb.setTank(t.key, gallons: v)
                    drafts[t.key] = nil
                }
            }
            .tint(Deck.cyan).controlSize(.small)
            .accessibilityLabel("\(t.name) fuel")
        }
    }

    private func stationRow(_ st: EFBStation) -> some View {
        HStack(spacing: 6 * s) {
            Text(st.name).deckSys(12.5, .medium).foregroundStyle(Deck.white).lineLimit(1)
            Spacer()
            ForEach([-50, -10], id: \.self) { step in
                DeckKey(title: "\(step)", height: 26, size: 11) { efb.setStation(st.index, pounds: st.pounds + Double(step)) }
                    .frame(width: 44 * s)
            }
            Text(String(format: "%.0f lb", st.pounds)).deckNum(13).foregroundStyle(Deck.cyan)
                .frame(minWidth: 70 * s, alignment: .trailing)
            ForEach([10, 50], id: \.self) { step in
                DeckKey(title: "+\(step)", height: 26, size: 11) { efb.setStation(st.index, pounds: st.pounds + Double(step)) }
                    .frame(width: 44 * s)
            }
        }
    }

    private var weights: some View {
        VStack(alignment: .leading, spacing: 8 * s) {
            DeckLabel(text: "Weight and balance")
            row("Empty", efb.emptyLb)
            row("Payload", efb.payloadLb)
            row("Fuel", efb.fuelLb)
            Rectangle().fill(Deck.rule).frame(height: 1)
            let over = (efb.totalLb ?? 0) > (efb.maxGrossLb ?? .infinity)
            HStack {
                Text("Total").deckSys(12.5, .bold).foregroundStyle(Deck.white)
                Spacer()
                Text(efb.totalLb.map { String(format: "%.0f lb", $0) } ?? "–").deckNum(14)
                    .foregroundStyle(over ? Deck.red : Deck.green)
                Text(efb.maxGrossLb.map { String(format: "of %.0f max", $0) } ?? "").deckNum(11.5).foregroundStyle(Deck.label)
            }
            if let total = efb.totalLb, let max = efb.maxGrossLb, max > 0 {
                GeometryReader { g in
                    ZStack(alignment: .leading) {
                        Capsule().fill(Deck.plate)
                        Capsule().fill(over ? Deck.red : Deck.green).frame(width: g.size.width * min(1, total / max))
                    }
                }
                .frame(height: 6 * s)
                if over {
                    Text(String(format: "%.0f lb over the maximum.", total - max)).deckSys(11.5, .medium).foregroundStyle(Deck.red)
                }
            }
            row("Centre of gravity", efb.cgPercent, format: "%.1f %% MAC")
        }
    }

    private func row(_ name: String, _ v: Double?, format: String = "%.0f lb") -> some View {
        HStack {
            Text(name).deckSys(12.5).foregroundStyle(Deck.label)
            Spacer()
            Text(v.map { String(format: format, $0) } ?? "–").deckNum(13).foregroundStyle(Deck.white)
        }
    }
}

// MARK: - weather

private struct WeatherPage: View {
    let d: SimData?
    var efb: EFBState
    @Environment(\.deckScale) private var s

    var body: some View {
        let w = efb.weather
        VStack(spacing: 10 * s) {
            DeckGlass {
                VStack(alignment: .leading, spacing: 10 * s) {
                    DeckLabel(text: "At the aircraft")
                    grid([
                        ("Wind", d.map { String(format: "%03.0f° %.0f kt", $0.windFrom, $0.windKt) }),
                        ("Temperature", w.oatC.map { String(format: "%.0f °C  %.0f °F", $0, $0 * 9 / 5 + 32) }),
                        ("QNH", w.qnhMb.map { String(format: "%.0f hPa  %.2f inHg", $0, $0 / 33.8639) }),
                        ("Visibility", w.visibilityM.map { vis($0) }),
                        ("Clouds", w.inCloud ? "In cloud" : "Clear of cloud"),
                        ("Precipitation", w.precip & 8 != 0 ? "Snow" : w.precip & 4 != 0 ? "Rain" : "None"),
                        ("Pressure altitude", w.pressureAltFt.map { String(format: "%.0f ft", $0) }),
                        ("Density altitude", w.densityAltFt.map { String(format: "%.0f ft", $0) }),
                    ])
                }
            }
            DeckGlass {
                VStack(alignment: .leading, spacing: 10 * s) {
                    DeckLabel(text: "Altimeter")
                    HStack(alignment: .firstTextBaseline) {
                        Text(w.baroSetInHg.map { String(format: "%.2f inHg  %.0f hPa", $0, $0 * 33.8639) } ?? "–")
                            .deckNum(18).foregroundStyle(Deck.cyan)
                        Spacer()
                        DeckKey(title: "SET TO QNH", height: 32, size: 11.5) { efb.syncAltimeter() }
                            .frame(width: 130 * s)
                            .help("Sets the altimeter to the local pressure (MSFS's B key)")
                    }
                    if let set = w.baroSetInHg, let q = w.qnhInHg, abs(set - q) > 0.015 {
                        Text(String(format: "Off by %.0f ft from local pressure.", (set - q) * 1000))
                            .deckSys(11.5, .medium).foregroundStyle(Deck.amber)
                    }
                }
            }
        }
    }

    private func vis(_ m: Double) -> String {
        m >= 9999 ? "10 km or more" : String(format: "%.1f km  %.1f SM", m / 1000, m / 1609.34)
    }

    private func grid(_ rows: [(String, String?)]) -> some View {
        VStack(spacing: 7 * s) {
            ForEach(rows, id: \.0) { name, value in
                HStack {
                    Text(name).deckSys(12.5).foregroundStyle(Deck.label)
                    Spacer()
                    Text(value ?? "–").deckNum(13).foregroundStyle(Deck.white)
                }
            }
        }
    }
}

// MARK: - checklist

private struct ChecklistPage: View {
    let aircraft: String
    @State private var done: Set<String> = []
    @Environment(\.deckScale) private var s

    var body: some View {
        let sections = Checklists.forAircraft(aircraft)
        let next = sections.lazy.flatMap { sec in sec.items.map { key(sec, $0) } }.first { !done.contains($0) }
        VStack(spacing: 10 * s) {
            HStack {
                Text(AircraftProfile.find(aircraft).name).deckSys(13, .bold).foregroundStyle(Deck.white)
                Spacer()
                DeckKey(title: "RESET", height: 28, size: 11) { done = [] }.frame(width: 80 * s)
            }
            ForEach(sections) { sec in
                DeckGlass {
                    VStack(alignment: .leading, spacing: 6 * s) {
                        let all = sec.items.allSatisfy { done.contains(key(sec, $0)) }
                        HStack {
                            DeckLabel(text: sec.title, color: all ? Deck.green : Deck.label)
                            Spacer()
                            if all { Text("COMPLETE").deckSys(10, .bold).foregroundStyle(Deck.green) }
                        }
                        ForEach(sec.items, id: \.self) { it in
                            let k = key(sec, it)
                            let isDone = done.contains(k)
                            Button {
                                if isDone { done.remove(k) } else { done.insert(k) }
                            } label: {
                                HStack(spacing: 8 * s) {
                                    Image(systemName: isDone ? "checkmark.square.fill" : "square")
                                        .foregroundStyle(isDone ? Deck.green : k == next ? Deck.cyan : Deck.dim)
                                    Text(it.item).deckSys(12.5, k == next ? .bold : .regular)
                                        .foregroundStyle(isDone ? Deck.dim : Deck.white)
                                    Spacer(minLength: 8)
                                    Text(it.action.uppercased()).deckSys(11.5, .semibold)
                                        .foregroundStyle(isDone ? Deck.dim : k == next ? Deck.cyan : Deck.label)
                                }
                                .padding(.vertical, 3 * s)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            Text("Trim's short checklist for the sim, not the aircraft's official one.")
                .deckSys(10.5).foregroundStyle(Deck.dim)
        }
        .onChange(of: aircraft) { done = [] }
    }

    private func key(_ sec: ChecklistSection, _ it: ChecklistItem) -> String { sec.title + "|" + it.item }
}


// MARK: - shared bits

private func fmtTime(_ seconds: Double) -> String {
    guard seconds.isFinite, seconds >= 0 else { return "–" }
    let m = Int(seconds / 60)
    return String(format: "%d:%02d", m / 60, m % 60)
}

private func distBrg(_ la1: Double, _ lo1: Double, _ la2: Double, _ lo2: Double) -> (nm: Double, brg: Double) {
    let p1 = la1 * .pi / 180, p2 = la2 * .pi / 180, dl = (lo2 - lo1) * .pi / 180
    let a = pow(sin((p2 - p1) / 2), 2) + cos(p1) * cos(p2) * pow(sin(dl / 2), 2)
    let d = 2 * asin(min(1, sqrt(a))) * 3440.065
    let y = sin(dl) * cos(p2), x = cos(p1) * sin(p2) - sin(p1) * cos(p2) * cos(dl)
    return (d, (atan2(y, x) * 180 / .pi + 360).truncatingRemainder(dividingBy: 360))
}

private struct KV: View {
    let name: String
    let value: String
    var color: Color = Deck.white
    @Environment(\.deckScale) private var s
    var body: some View {
        HStack {
            Text(name).deckSys(12.5).foregroundStyle(Deck.label)
            Spacer()
            Text(value).deckNum(13).foregroundStyle(color)
        }
    }
}

// MARK: - airports

private struct AirportsPage: View {
    let d: SimData?
    var efb: EFBState
    let glideRatio: Double
    @AppStorage("trim.deck.efbAirport") private var selected = ""
    @State private var search = ""
    @Environment(\.deckScale) private var s

    private var glideNm: Double? {
        guard glideRatio > 0, let d, !d.onGround else { return nil }
        return d.aglFt / 6076 * glideRatio
    }

    var body: some View {
        VStack(spacing: 10 * s) {
            HStack(spacing: 6 * s) {
                if let p = d?.plan {
                    if !p.dep.isEmpty { quick(p.dep, "DEP") }
                    if !p.dest.isEmpty { quick(p.dest, "DEST") }
                }
                TextField("ICAO", text: $search)
                    .textFieldStyle(.roundedBorder).frame(width: 110 * s)
                    .onSubmit { open(search); search = "" }
                Spacer()
            }
            if !selected.isEmpty { detail(selected) }
            DeckGlass {
                VStack(alignment: .leading, spacing: 6 * s) {
                    HStack {
                        DeckLabel(text: "Nearest airports")
                        Spacer()
                        if let g = glideNm { Text(String(format: "Glide range %.1f nm", g)).deckSys(11, .medium).foregroundStyle(Deck.green) }
                    }
                    if efb.nearest.isEmpty {
                        Text(d?.menu == true ? "Shown once the flight starts." : "Waiting for the PC's list (every 30 s in flight).")
                            .deckSys(11.5).foregroundStyle(Deck.label)
                    }
                    ForEach(efb.nearest) { a in
                        Button { open(a.id) } label: {
                            HStack(spacing: 10 * s) {
                                Text(a.id).deckNum(13.5, .bold).foregroundStyle(a.id == selected ? Deck.cyan : Deck.white)
                                    .frame(width: 64 * s, alignment: .leading)
                                Text(String(format: "%.1f nm", a.distNm)).deckNum(13).foregroundStyle(Deck.white)
                                    .frame(width: 70 * s, alignment: .trailing)
                                Text(String(format: "%03.0f°", magnetic(a.bearing))).deckNum(13).foregroundStyle(Deck.label)
                                    .frame(width: 50 * s, alignment: .trailing)
                                Text(String(format: "%.0f ft", a.elevFt)).deckNum(12).foregroundStyle(Deck.label)
                                Spacer()
                                if let g = glideNm, a.distNm <= g {
                                    Text("IN GLIDE").deckSys(10, .bold).foregroundStyle(Deck.green)
                                }
                            }
                            .padding(.vertical, 2 * s)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
        .onAppear { if !selected.isEmpty { efb.requestAirport(selected) } }
    }

    private func magnetic(_ trueBrg: Double) -> Double {
        let v = d?.magvar ?? 0
        return ((trueBrg - v).truncatingRemainder(dividingBy: 360) + 360).truncatingRemainder(dividingBy: 360)
    }

    private func open(_ icao: String) {
        let c = icao.uppercased().filter { $0.isLetter || $0.isNumber }
        guard !c.isEmpty else { return }
        selected = c
        efb.requestAirport(c)
    }

    private func quick(_ icao: String, _ label: String) -> some View {
        DeckKey(title: "\(label) \(icao)", height: 28, size: 11) { open(icao) }.frame(width: 120 * s)
    }

    @ViewBuilder private func detail(_ icao: String) -> some View {
        DeckGlass {
            VStack(alignment: .leading, spacing: 8 * s) {
                if let a = efb.airports[icao] {
                    HStack(alignment: .firstTextBaseline) {
                        Text(a.icao).deckNum(18, .heavy).foregroundStyle(Deck.cyan)
                        Text(a.name).deckSys(13, .medium).foregroundStyle(Deck.white).lineLimit(1)
                        Spacer()
                        Text(String(format: "Elev %.0f ft", a.elevFt)).deckNum(12).foregroundStyle(Deck.label)
                    }
                    if let d, let la = d.lat, let lo = d.lon, !d.menu {
                        let db = distBrg(la, lo, a.lat, a.lon)
                        KV(name: "From here", value: String(format: "%.1f nm  %03.0f°", db.nm, magnetic(db.brg)))
                    }
                    DeckLabel(text: "Runways")
                    if a.runways.isEmpty { Text("None reported.").deckSys(11.5).foregroundStyle(Deck.label) }
                    let best = bestEnd(a)
                    ForEach(a.runways) { r in runway(r, best: best) }
                    if !a.frequencies.isEmpty {
                        DeckLabel(text: "Frequencies")
                        ForEach(a.frequencies) { f in
                            HStack {
                                Text(f.kind).deckSys(12.5, .medium).foregroundStyle(Deck.white).frame(width: 110 * s, alignment: .leading)
                                Text(f.name).deckSys(11.5).foregroundStyle(Deck.label).lineLimit(1)
                                Spacer()
                                Text(String(format: "%.3f", f.mhz)).deckNum(13.5).foregroundStyle(Deck.green)
                                DeckKey(title: "COM1 STBY", height: 24, size: 10) {
                                    efb.send?("COM_STBY_RADIO_SET_HZ", Int((f.mhz * 1_000_000).rounded()))
                                }
                                .frame(width: 84 * s)
                            }
                        }
                    }
                } else {
                    Text(efb.asked[icao] != nil ? "Asking the sim about \(icao)…" : icao).deckSys(12.5).foregroundStyle(Deck.label)
                }
            }
        }
    }

    /// The runway end with the most headwind.
    private func bestEnd(_ a: EFBAirport) -> String? {
        guard let d, d.windKt >= 3 else { return nil }
        return a.runways.flatMap(\.ends).max { head($0) < head($1) }?.ident
    }

    private func head(_ e: EFBRunwayEnd) -> Double {
        guard let d else { return 0 }
        return d.windKt * cos((d.windFrom - e.headingTrue) * .pi / 180)
    }

    private func runway(_ r: EFBRunway, best: String?) -> some View {
        VStack(alignment: .leading, spacing: 3 * s) {
            HStack {
                Text(r.name).deckNum(14, .bold).foregroundStyle(Deck.white)
                Text(String(format: "%.0f × %.0f ft", r.lengthFt, r.widthFt)).deckNum(12).foregroundStyle(Deck.label)
                Text(r.surface).deckSys(11.5).foregroundStyle(Deck.label)
                Spacer()
            }
            HStack(spacing: 14 * s) {
                ForEach(r.ends, id: \.ident) { e in
                    let h = head(e)
                    let x = (d?.windKt ?? 0) * sin(((d?.windFrom ?? 0) - e.headingTrue) * .pi / 180)
                    HStack(spacing: 4 * s) {
                        Text(e.ident).deckNum(12.5, .bold).foregroundStyle(e.ident == best ? Deck.green : Deck.white)
                        Text(String(format: "%@%.0f", h >= 0 ? "▼" : "▲", abs(h))).deckNum(11.5)
                            .foregroundStyle(h >= 0 ? Deck.green : Deck.amber)
                            .help(h >= 0 ? "Headwind" : "Tailwind")
                        Text(String(format: "%@%.0f", x >= 0 ? "◀" : "▶", abs(x))).deckNum(11.5).foregroundStyle(Deck.label)
                            .help("Crosswind")
                        if e.ident == best { Text("BEST").deckSys(9.5, .bold).foregroundStyle(Deck.green) }
                    }
                }
            }
        }
        .padding(.vertical, 3 * s)
    }
}

// MARK: - performance

private struct PerformancePage: View {
    let d: SimData?
    var efb: EFBState
    let glideRatio: Double
    @AppStorage("trim.efb.descentTarget") private var targetText = ""
    @Environment(\.deckScale) private var s

    var body: some View {
        VStack(spacing: 10 * s) {
            DeckGlass { speeds }
            DeckGlass { fuel }
            DeckGlass { descent }
            if glideRatio > 0 { DeckGlass { glide } }
        }
    }

    private func kt(_ v: Double?) -> String { v.flatMap { $0 > 1 ? String(format: "%.0f kt", $0) : nil } ?? "–" }

    private var speeds: some View {
        VStack(alignment: .leading, spacing: 6 * s) {
            HStack {
                DeckLabel(text: "Speeds")
                Spacer()
                Text(efb.facts.kind).deckSys(11, .medium).foregroundStyle(Deck.label)
            }
            KV(name: "Stall, landing config (Vs0)", value: kt(d?.vs0))
            KV(name: "Stall, clean (Vs1)", value: kt(d?.vs1))
            KV(name: "Rotate", value: kt(efb.facts.vRotate ?? efb.facts.vTakeoff))
            KV(name: "Climb", value: kt(efb.facts.vClimb))
            KV(name: "Approach (1.3 × Vs0)", value: kt(d.map { $0.vs0 * 1.3 }), color: Deck.cyan)
            KV(name: "Cruise (design)", value: kt(d?.vc))
            KV(name: "Never exceed", value: kt(d?.vne), color: Deck.red)
            Text("From the aircraft's own design numbers in MSFS.").deckSys(10.5).foregroundStyle(Deck.dim)
        }
    }

    private var fuelGal: Double { efb.fuelGallons > 0 ? efb.fuelGallons : (d?.fuelGal ?? 0) }

    private var fuel: some View {
        let ff = d?.fuelFlow ?? 0
        let hours = ff > 0.1 ? fuelGal / ff : .infinity
        let gs = d?.groundKt ?? 0
        let atDest: Double? = (d?.destETE).flatMap { ete in ete > 0 && ff > 0.1 ? fuelGal - ff * ete / 3600 : nil }
        let reserve = ff * 0.75
        return VStack(alignment: .leading, spacing: 6 * s) {
            DeckLabel(text: "Fuel")
            KV(name: "On board", value: String(format: "%.1f gal", fuelGal))
            KV(name: "Flow", value: ff > 0.1 ? String(format: "%.1f gal/h", ff) : "–")
            KV(name: "Endurance", value: hours.isFinite ? fmtTime(hours * 3600) : "–")
            KV(name: "Range at this ground speed", value: hours.isFinite && gs > 20 ? String(format: "%.0f nm", hours * gs) : "–")
            if let left = atDest {
                KV(name: "At destination", value: String(format: "%.1f gal", left), color: left < reserve ? Deck.red : Deck.green)
                if left < reserve {
                    Text(String(format: "Under the 45-minute reserve (%.1f gal).", reserve)).deckSys(11.5, .medium).foregroundStyle(Deck.red)
                }
            }
        }
    }

    /// The destination: the plan's last airport (its elevation from the airport record when the sim sent it).
    private var destination: (id: String, lat: Double, lon: Double, elevFt: Double?)? {
        guard let d else { return nil }
        if let code = d.plan?.dest, !code.isEmpty, let a = efb.airports[code] { return (a.icao, a.lat, a.lon, a.elevFt) }
        if let last = d.route?.last { return (last.id, last.lat, last.lon, last.altFt) }
        return nil
    }

    private var descent: some View {
        VStack(alignment: .leading, spacing: 6 * s) {
            DeckLabel(text: "Descent (3°)")
            if let d, let dest = destination, let la = d.lat, let lo = d.lon, !d.menu {
                let field = dest.elevFt ?? 0
                let target = Double(targetText) ?? (field + 1000)
                let lose = d.altFt - target
                let dist = distBrg(la, lo, dest.lat, dest.lon).nm
                let needNm = max(0, lose / 318)
                let vs = d.groundKt * 5.3
                HStack {
                    Text("Level at").deckSys(12.5).foregroundStyle(Deck.label)
                    TextField(String(format: "%.0f", field + 1000), text: $targetText)
                        .textFieldStyle(.roundedBorder).frame(width: 90 * s)
                    Text("ft over \(dest.id)").deckSys(12.5).foregroundStyle(Deck.label)
                    Spacer()
                }
                KV(name: "To \(dest.id)", value: String(format: "%.1f nm", dist))
                KV(name: "Descent needs", value: String(format: "%.1f nm  (%.0f ft)", needNm, max(0, lose)))
                KV(name: "Vertical speed for 3°", value: String(format: "%.0f fpm", vs))
                let start = dist - needNm
                Text(lose <= 0 ? "At or below the target." : start > 0 ? String(format: "Start down in %.1f nm.", start) : "Start down now.")
                    .deckSys(13, .bold).foregroundStyle(lose <= 0 ? Deck.label : start > 2 ? Deck.green : Deck.amber)
            } else {
                Text("Needs a flight plan and the aircraft's position.").deckSys(11.5).foregroundStyle(Deck.label)
            }
        }
    }

    private var glide: some View {
        VStack(alignment: .leading, spacing: 6 * s) {
            DeckLabel(text: "Engine failure")
            if let d, !d.onGround {
                let range = d.aglFt / 6076 * glideRatio
                KV(name: "Glide range (about \(Int(glideRatio)):1)", value: String(format: "%.1f nm", range), color: Deck.green)
                if let n = efb.nearest.first {
                    KV(name: "Nearest airport", value: String(format: "%@  %.1f nm", n.id, n.distNm),
                       color: n.distNm <= range ? Deck.green : Deck.amber)
                }
            } else {
                Text("Shown in the air.").deckSys(11.5).foregroundStyle(Deck.label)
            }
        }
    }
}

// MARK: - notes and timer

private struct NotesPage: View {
    @AppStorage("trim.efb.notes") private var notes = ""
    @AppStorage("trim.efb.timerStart") private var start = 0.0     // 0: stopped
    @AppStorage("trim.efb.timerHeld") private var held = 0.0
    @Environment(\.deckScale) private var s

    var body: some View {
        VStack(spacing: 10 * s) {
            DeckGlass {
                HStack(spacing: 10 * s) {
                    DeckLabel(text: "Timer")
                    TimelineView(.periodic(from: .now, by: 0.5)) { t in
                        let now = t.date.timeIntervalSinceReferenceDate
                        let total = held + (start > 0 ? now - start : 0)
                        Text(String(format: "%02d:%02d:%02d", Int(total) / 3600, Int(total) / 60 % 60, Int(total) % 60))
                            .deckNum(22, .heavy).foregroundStyle(start > 0 ? Deck.green : Deck.white)
                    }
                    Spacer()
                    DeckKey(title: start > 0 ? "STOP" : "START", height: 30, size: 11) {
                        let now = Date.timeIntervalSinceReferenceDate
                        if start > 0 { held += now - start; start = 0 } else { start = now }
                    }
                    .frame(width: 80 * s)
                    DeckKey(title: "RESET", height: 30, size: 11) { start = 0; held = 0 }.frame(width: 80 * s)
                }
            }
            DeckGlass {
                VStack(alignment: .leading, spacing: 6 * s) {
                    DeckLabel(text: "Scratchpad")
                    TextEditor(text: $notes)
                        .font(.system(size: 14 * s, design: .monospaced))
                        .scrollContentBackground(.hidden)
                        .foregroundStyle(Deck.white)
                        .frame(minHeight: 220 * s)
                    Text("Clearances, frequencies, anything. Kept between flights.").deckSys(10.5).foregroundStyle(Deck.dim)
                }
            }
        }
    }
}
