import MapKit
import SwiftUI

/// Where the aircraft has been this flight: a thin white breadcrumb on the map.
@MainActor @Observable
final class DeckTrail {
    private(set) var points: [CLLocationCoordinate2D] = []

    func add(_ c: CLLocationCoordinate2D) {
        if let last = points.last {
            let nm = deckDistanceNM(last, c)
            if nm > 25 { points = [c]; return }      // a jump: a new flight or a teleport
            if nm < 0.03 { return }
        }
        points.append(c)
        if points.count > 4000 { points.removeFirst(points.count - 4000) }
    }
}

func deckDistanceNM(_ a: CLLocationCoordinate2D, _ b: CLLocationCoordinate2D) -> Double {
    let dLat = (b.latitude - a.latitude) * 60
    let dLon = (b.longitude - a.longitude) * 60 * cos(a.latitude * .pi / 180)
    return (dLat * dLat + dLon * dLon).squareRoot()
}

/// True bearing from a to b, degrees.
func deckBearing(_ a: CLLocationCoordinate2D, _ b: CLLocationCoordinate2D) -> Double {
    let dLat = b.latitude - a.latitude
    let dLon = (b.longitude - a.longitude) * cos(a.latitude * .pi / 180)
    let deg = atan2(dLon, dLat) * 180 / .pi
    return deg < 0 ? deg + 360 : deg
}

func deckOffset(_ c: CLLocationCoordinate2D, nm: Double, bearing: Double) -> CLLocationCoordinate2D {
    let b = bearing * .pi / 180
    let lat = c.latitude + nm * cos(b) / 60
    let lon = c.longitude + nm * sin(b) / (60 * max(0.05, cos(c.latitude * .pi / 180)))
    return CLLocationCoordinate2D(latitude: lat, longitude: lon)
}

/// The moving map: the aircraft, its breadcrumb, the active leg in magenta, the next waypoint, a range ring, wind.
struct DeckMap: View {
    let d: SimData?
    let live: Bool
    let status: String
    let trail: DeckTrail
    var send: (String, Int) -> Void = { _, _ in }

    /// How much map shows: about this many nautical miles from the aircraft to the top edge.
    @AppStorage("trim.deck.rangeNM") private var range = 10.0
    @AppStorage("trim.deck.headingUp") private var headingUp = true
    @AppStorage("trim.deck.satellite") private var satellite = false
    @State private var position: MapCameraPosition = .automatic
    /// Off once the pilot drags the map away; CENTRE (or 30 s alone) brings the aircraft back.
    @State private var following = true
    @State private var lastTouch = 0.0
    @Environment(\.deckScale) private var sc

    private static let metresPerRangeNM = 1852 * 3.6
    private static let rings: [Double] = [0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500]
    /// The range ring: the roundest distance that still fits.
    private var ring: Double { Self.rings.last { $0 <= range * 0.95 } ?? 0.5 }

    private var me: CLLocationCoordinate2D? {
        // in MSFS's menus the position is meaningless (it sits near 0°, 0°): no aircraft on the map then
        guard live, let d, d.flying != false, let la = d.lat, let lo = d.lon, abs(la) > 0.01 || abs(lo) > 0.01 else { return nil }
        return CLLocationCoordinate2D(latitude: la, longitude: lo)
    }
    private var heading: Double { d.map { $0.hdgTrue ?? $0.heading } ?? 0 }
    private var mapUp: Double { headingUp ? heading : 0 }
    /// MSFS's GPS next waypoint, unless it has none worth showing: VFR missions report a made-up "ATC.".
    private var gpsHasNext: Bool {
        guard let d, let la = d.wpNextLat, let lo = d.wpNextLon, !(la == 0 && lo == 0) else { return false }
        let id = d.wpNext.trimmingCharacters(in: .whitespaces)
        return !id.isEmpty && id != "ATC." && id != "ATC"
    }
    /// The leg being flown, from the route itself: the leg the aircraft is closest to.
    private var routeLeg: (prev: SimRoutePoint, next: SimRoutePoint)? {
        guard let me, route.count > 1 else { return nil }
        var best: (Int, Double, Double)?
        for i in 0..<(route.count - 1) {
            let a = route[i].coordinate, b = route[i + 1].coordinate
            // flat miles around the leg's start: plenty for a leg
            let k = cos(a.latitude * .pi / 180)
            let bx = (b.longitude - a.longitude) * 60 * k, by = (b.latitude - a.latitude) * 60
            let px = (me.longitude - a.longitude) * 60 * k, py = (me.latitude - a.latitude) * 60
            let len2 = bx * bx + by * by
            let t = len2 > 0 ? max(0, min(1, (px * bx + py * by) / len2)) : 0
            let dist = hypot(px - t * bx, py - t * by)
            if best == nil || dist < best!.1 - 0.05 { best = (i, dist, t) }
        }
        guard var (i, _, t) = best else { return nil }
        if t > 0.97 && i + 2 < route.count { i += 1; t = 0 }
        return (route[i], route[i + 1])
    }
    private var nextWp: CLLocationCoordinate2D? {
        if gpsHasNext, let d, let la = d.wpNextLat, let lo = d.wpNextLon { return CLLocationCoordinate2D(latitude: la, longitude: lo) }
        return routeLeg?.next.coordinate
    }
    private var prevWp: CLLocationCoordinate2D? {
        if gpsHasNext {
            guard let d, let la = d.wpPrevLat, let lo = d.wpPrevLon, !(la == 0 && lo == 0) else { return nil }
            return CLLocationCoordinate2D(latitude: la, longitude: lo)
        }
        return routeLeg?.prev.coordinate
    }
    private var nextIdent: String { gpsHasNext ? (d?.wpNext ?? "") : (routeLeg?.next.id ?? "") }

    private var route: [SimRoutePoint] { d?.route ?? [] }
    /// In MSFS's menus with a mission chosen: the map shows the planned route, framed whole, with no aircraft.
    private var briefing: Bool { me == nil && route.count > 1 }

    private struct BriefKey: Equatable { var n: Int; var a, b: Double }
    private var briefKey: BriefKey? {
        guard briefing, let f = route.first, let l = route.last else { return nil }
        return BriefKey(n: route.count, a: f.lat + l.lon, b: route.map(\.lat).reduce(0, +))
    }

    private func briefingCamera() -> MapCameraPosition? {
        guard briefing else { return nil }
        let lats = route.map(\.lat), lons = route.map(\.lon)
        guard let a = lats.min(), let b = lats.max(), let c = lons.min(), let e = lons.max() else { return nil }
        let span = MKCoordinateSpan(latitudeDelta: max(0.02, (b - a) * 1.5), longitudeDelta: max(0.02, (e - c) * 1.5))
        return .region(MKCoordinateRegion(center: CLLocationCoordinate2D(latitude: (a + b) / 2, longitude: (c + e) / 2), span: span))
    }

    private struct CameraKey: Equatable { var lat, lon, up, range: Double; var following: Bool }
    private var cameraKey: CameraKey? {
        me.map { CameraKey(lat: $0.latitude, lon: $0.longitude, up: (mapUp * 2).rounded() / 2, range: range, following: following) }
    }

    private func camera() -> MapCameraPosition? {
        guard let me else { return nil }
        // heading up: the aircraft sits low on the map so more of what's ahead shows
        return .camera(MapCamera(centerCoordinate: followCentre(me), distance: range * Self.metresPerRangeNM, heading: mapUp, pitch: 0))
    }

    private func followCentre(_ me: CLLocationCoordinate2D) -> CLLocationCoordinate2D {
        headingUp ? deckOffset(me, nm: range * 0.42, bearing: mapUp) : me
    }

    private func zoom(_ factor: Double) {
        withAnimation(.easeOut(duration: 0.25)) { range = min(500, max(0.5, range * factor)) }
    }

    var body: some View {
        MapReader { proxy in
            ZStack {
                Map(position: $position, interactionModes: [.zoom, .pan]) {
                    if trail.points.count > 1 {
                        MapPolyline(coordinates: trail.points).stroke(Color.white.opacity(0.55), lineWidth: 2)
                    }
                    // the whole flight plan, thin; the leg being flown is drawn thick on top
                    if route.count > 1 {
                        MapPolyline(coordinates: route.map(\.coordinate))
                            .stroke(Deck.magenta.opacity(0.6), style: StrokeStyle(lineWidth: 2.5, lineJoin: .round))
                        ForEach(route.indices, id: \.self) { i in
                            if briefing || route[i].id != nextIdent {
                                Annotation("", coordinate: route[i].coordinate, anchor: .center) {
                                    RouteFix(point: route[i], showLabel: briefing || range <= 80 || route[i].isAirport)
                                }
                                .annotationTitles(.hidden)
                            }
                        }
                    }
                    if let a = prevWp, let b = nextWp {
                        MapPolyline(coordinates: [a, b]).stroke(Deck.magenta, lineWidth: 4)
                    } else if let me, let b = nextWp {
                        MapPolyline(coordinates: [me, b]).stroke(Deck.magenta, style: StrokeStyle(lineWidth: 3, dash: [9, 6]))
                    }
                    if let b = nextWp {
                        Annotation("", coordinate: b, anchor: .center) { WaypointMark(ident: nextIdent) }
                            .annotationTitles(.hidden)
                    }
                    if let me {
                        Annotation("", coordinate: me, anchor: .center) {
                            Ownship().rotationEffect(.degrees(heading - mapUp))
                        }
                        .annotationTitles(.hidden)
                    }
                }
                .mapStyle(satellite ? .hybrid(elevation: .realistic, pointsOfInterest: .excludingAll)
                                    : .standard(elevation: .realistic, emphasis: .muted, pointsOfInterest: .excludingAll))
                .environment(\.colorScheme, .dark)
                .saturation(satellite ? 0.85 : 0.6)
                .opacity(me == nil && !briefing ? 0.3 : 1)
                // the pilot's own pinch, scroll and drag: zoom keeps following, a real drag lets go of the aircraft
                .onMapCameraChange(frequency: .continuous) { _ in
                    if position.positionedByUser { lastTouch = Date.timeIntervalSinceReferenceDate }
                }
                .onMapCameraChange(frequency: .onEnd) { ctx in
                    guard position.positionedByUser else { return }
                    lastTouch = Date.timeIntervalSinceReferenceDate
                    range = min(500, max(0.5, ctx.camera.distance / Self.metresPerRangeNM))
                    if let me, deckDistanceNM(ctx.camera.centerCoordinate, followCentre(me)) > range * 0.35 { following = false }
                }

                if let me, let c = proxy.convert(me, to: .local),
                   // measure a short step (the map won't convert points off its edge) and scale it up
                   let e = proxy.convert(deckOffset(me, nm: ring / 8, bearing: mapUp), to: .local) {
                    RangeRing(centre: c, radius: hypot(e.x - c.x, e.y - c.y) * 8, label: rangeText)
                        .allowsHitTesting(false)
                }

                overlays
                if me == nil && !briefing { empty }
            }
        }
        .background(Deck.glass)
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Deck.rule))
        .onChange(of: cameraKey) { _, _ in
            let now = Date.timeIntervalSinceReferenceDate
            if !following && now - lastTouch > 30 { following = true }
            // leave the map alone while a pinch or drag is under way
            guard following, now - lastTouch > 0.6, let c = camera() else { return }
            withAnimation(.linear(duration: 0.28)) { position = c }
        }
        .onChange(of: briefKey) { _, _ in
            if let c = briefingCamera() { withAnimation(.easeInOut(duration: 0.5)) { position = c } }
        }
        .onAppear { if let c = camera() ?? briefingCamera() { position = c } }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Moving map")
    }

    private var rangeText: String { String(format: "%g", ring) }

    // MARK: overlays

    private var overlays: some View {
        VStack(spacing: 0) {
            HStack(alignment: .top) {
                nextBlock
                briefingBlock
                Spacer()
                HStack(spacing: 6) {
                    if me != nil || briefing {
                        chipKey("READ ROUTE") { send("TRIM_READ_ROUTE", 0) }
                            .help("Ask the PC to read the flight plan again, after changing it in MSFS")
                    }
                    if !following && me != nil {
                        chipKey("CENTRE", tint: Deck.cyan) { following = true; lastTouch = 0 }
                            .help("Bring the map back to the aircraft")
                    }
                    if !briefing {
                        chipKey(headingUp ? "HDG UP" : "NORTH UP") { headingUp.toggle() }
                            .help("Turn the map with the aircraft, or keep north up")
                    }
                    chipKey(satellite ? "SAT" : "MAP") { satellite.toggle() }
                        .help("Satellite or plain map")
                }
            }
            Spacer()
            HStack(alignment: .bottom) {
                windBlock
                Spacer()
                if !briefing {
                HStack(spacing: 0) {
                    DeckIconKey(icon: "minus.magnifyingglass", help: "Zoom out: more miles (or pinch, or −)") { zoom(2) }
                        .keyboardShortcut("-", modifiers: [])
                    Text("\(rangeText) NM")
                        .deckNum(13, .bold).foregroundStyle(Deck.white)
                        .frame(minWidth: 62)
                    DeckIconKey(icon: "plus.magnifyingglass", help: "Zoom in: fewer miles (or pinch, or +)") { zoom(0.5) }
                        .keyboardShortcut("=", modifiers: [])
                }
                .padding(4)
                .background(shade)
                }
            }
        }
        .padding(12)
    }

    /// In the menus: what the chosen mission is, before you press Fly.
    @ViewBuilder private var briefingBlock: some View {
        if briefing {
            let p = d?.plan
            let total = zip(route, route.dropFirst()).reduce(0.0) { $0 + deckDistanceNM($1.0.coordinate, $1.1.coordinate) }
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    DeckLabel(text: "Briefing")
                    if let t = p?.type, !t.isEmpty {
                        Text(t).deckSys(10.5, .heavy).tracking(0.6).foregroundStyle(Deck.cyan)
                    }
                }
                if let t = p?.title, !t.isEmpty {
                    Text(t).deckSys(16, .bold).foregroundStyle(Deck.white).lineLimit(2)
                }
                let dep = p?.dep.isEmpty == false ? p!.dep : (route.first?.id ?? "")
                let dest = p?.dest.isEmpty == false ? p!.dest : (route.last?.id ?? "")
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(dep).deckSys(15, .bold).foregroundStyle(Deck.magenta)
                    Image(systemName: "arrow.right").deckSys(11, .bold).foregroundStyle(Deck.label)
                    Text(dest).deckSys(15, .bold).foregroundStyle(Deck.magenta)
                }
                if let a = p?.depName, let b = p?.destName, !(a.isEmpty && b.isEmpty) {
                    Text(a == b || b.isEmpty ? a : "\(a) to \(b)")
                        .deckSys(11).foregroundStyle(Deck.label).lineLimit(2)
                }
                HStack(spacing: 14) {
                    mini("DIST", String(format: total < 100 ? "%.1f" : "%.0f", total), "NM")
                    mini("CRUISE", p?.cruiseFt.flatMap { $0 > 0 ? ($0 >= 18000 ? String(format: "FL%03.0f", $0 / 100) : String(format: "%.0f", $0)) : nil },
                         (p?.cruiseFt ?? 0) >= 18000 ? "" : "FT")
                    mini("FIXES", "\(route.filter { !$0.isPattern }.count)", "")
                }
                if let t = d?.title, !t.isEmpty {
                    Text(t).deckSys(11, .medium).foregroundStyle(Deck.label).lineLimit(1)
                }
                Text("Waiting for the flight to start").deckSys(11, .medium).foregroundStyle(Deck.amber)
            }
            .frame(maxWidth: 300, alignment: .leading)
            .padding(12)
            .background(shade)
        }
    }

    private var shade: some View {
        RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Color.black.opacity(0.74))
            .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Color.white.opacity(0.08)))
    }

    private func chipKey(_ t: String, tint: Color = Deck.white, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(t).deckSys(10.5, .bold).tracking(0.6).foregroundStyle(tint)
                .padding(.horizontal, 9).padding(.vertical, 6)
                .background(shade)
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder private var nextBlock: some View {
        if let d, me != nil {
            VStack(alignment: .leading, spacing: 6) {
                if !nextIdent.isEmpty {
                    let own = !gpsHasNext
                    let dist = own ? me.flatMap { m in routeLeg.map { deckDistanceNM(m, $0.next.coordinate) } } : d.wpDist
                    let brg = own ? me.flatMap { m in routeLeg.map { deckBearing(m, $0.next.coordinate) } } : d.wpBrg
                    let ete = own ? dist.flatMap { d.groundKt > 20 ? $0 / d.groundKt * 3600 : nil } : d.wpETE
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        DeckLabel(text: "Next")
                        Text(nextIdent).deckSys(17, .bold).foregroundStyle(Deck.magenta)
                    }
                    HStack(spacing: 14) {
                        mini("DIS", dist.map { String(format: $0 < 10 ? "%.1f" : "%.0f", $0) }, "NM")
                        mini("BRG", brg.map { String(format: "%03.0f°", $0) }, "")
                        mini("ETE", deckTime(ete), "")
                    }
                    if let x = d.xtk, abs(x) >= 0.1 {
                        Text(String(format: "XTK %.1f NM %@", abs(x), x > 0 ? "R" : "L"))
                            .deckNum(11, .bold).foregroundStyle(abs(x) > 1 ? Deck.amber : Deck.label)
                    }
                } else {
                    DeckLabel(text: "No flight plan")
                    Text("Load one in MSFS's world map or the GPS to see the route here.")
                        .deckSys(11).foregroundStyle(Deck.label)
                        .frame(maxWidth: 210, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(10)
            .background(shade)
        }
    }

    private func mini(_ label: String, _ value: String?, _ unit: String) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            DeckLabel(text: label)
            HStack(alignment: .firstTextBaseline, spacing: 2) {
                Text(value ?? "–").deckNum(14, .bold).foregroundStyle(value == nil ? Deck.dim : Deck.white)
                if !unit.isEmpty { Text(unit).deckSys(9, .bold).foregroundStyle(Deck.label) }
            }
        }
    }

    @ViewBuilder private var windBlock: some View {
        if let d, me != nil, d.windKt >= 1 {
            HStack(spacing: 8) {
                Image(systemName: "arrow.up")
                    .deckSys(17, .heavy)
                    .foregroundStyle(Deck.white)
                    .rotationEffect(.degrees(d.windFrom + 180 - mapUp))
                VStack(alignment: .leading, spacing: 0) {
                    Text(String(format: "%03.0f°", d.windFrom)).deckNum(12.5, .bold).foregroundStyle(Deck.white)
                    Text(String(format: "%.0f KT", d.windKt)).deckNum(11, .bold).foregroundStyle(Deck.label)
                }
            }
            .padding(.horizontal, 10).padding(.vertical, 7)
            .background(shade)
            .padding(.bottom, 20)   // keep Apple's map credit below it readable
            .accessibilityElement(children: .combine)
            .accessibilityLabel(String(format: "Wind from %.0f degrees, %.0f knots", d.windFrom, d.windKt))
        }
    }

    private var empty: some View {
        VStack(spacing: 10) {
            Image(systemName: "map").deckSys(30, .light).foregroundStyle(Deck.label)
            Text(emptyText)
                .deckSys(14).foregroundStyle(Deck.white)
                .multilineTextAlignment(.center).frame(maxWidth: 380)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(18)
        .background(shade)
    }

    private var emptyText: String {
        if !live { return status }
        return "Live from MSFS, but the PC isn't sending the aircraft's position yet. The map starts once the PC's agent has the update."
    }
}

/// The aircraft on the map: a white silhouette with a dark edge, nose up.
private struct Ownship: View {
    var body: some View {
        ZStack {
            OwnshipShape().fill(Color.black.opacity(0.7)).frame(width: 32, height: 32)
            OwnshipShape().fill(Deck.white).frame(width: 28, height: 28)
        }
        .shadow(color: .black.opacity(0.5), radius: 2, y: 1)
        .accessibilityLabel("Your aircraft")
    }
}

private struct OwnshipShape: Shape {
    func path(in r: CGRect) -> Path {
        let w = r.width, h = r.height, x = r.minX, y = r.minY
        var p = Path()
        func pt(_ a: CGFloat, _ b: CGFloat) -> CGPoint { CGPoint(x: x + a * w, y: y + b * h) }
        p.move(to: pt(0.5, 0.0))
        p.addLine(to: pt(0.56, 0.12)); p.addLine(to: pt(0.56, 0.36))
        p.addLine(to: pt(0.98, 0.58)); p.addLine(to: pt(0.98, 0.66)); p.addLine(to: pt(0.56, 0.56))
        p.addLine(to: pt(0.555, 0.82)); p.addLine(to: pt(0.70, 0.93)); p.addLine(to: pt(0.70, 0.99))
        p.addLine(to: pt(0.5, 0.94))
        p.addLine(to: pt(0.30, 0.99)); p.addLine(to: pt(0.30, 0.93)); p.addLine(to: pt(0.445, 0.82))
        p.addLine(to: pt(0.44, 0.56)); p.addLine(to: pt(0.02, 0.66)); p.addLine(to: pt(0.02, 0.58))
        p.addLine(to: pt(0.44, 0.36)); p.addLine(to: pt(0.44, 0.12))
        p.closeSubpath()
        return p
    }
}

extension SimRoutePoint {
    var coordinate: CLLocationCoordinate2D { CLLocationCoordinate2D(latitude: lat, longitude: lon) }
}

/// A fix on the flight plan: a small magenta ring, its name, and its altitude when the plan gives one.
private struct RouteFix: View {
    let point: SimRoutePoint
    let showLabel: Bool
    var body: some View {
        let airport = point.isAirport, pattern = point.isPattern
        let size: CGFloat = airport ? 13 : pattern ? 6 : 9
        VStack(spacing: 2) {
            ZStack {
                Circle().fill(Color.black.opacity(0.7))
                Circle().strokeBorder(pattern ? Deck.magenta.opacity(0.7) : Deck.magenta, lineWidth: airport ? 2.5 : pattern ? 1.5 : 2)
                if airport { Circle().fill(Deck.magenta).padding(4) }
            }
            .frame(width: size, height: size)
            if showLabel && !point.id.isEmpty {
                VStack(spacing: 0) {
                    Text(point.id)
                        .font(.system(size: airport ? 12 : pattern ? 9 : 10.5, weight: airport ? .heavy : pattern ? .semibold : .bold))
                        .foregroundStyle(pattern ? Deck.label : Deck.white)
                    if !pattern, let a = point.altFt, a > 0 {
                        Text(a >= 18000 ? String(format: "FL%03.0f", a / 100) : String(format: "%.0f", a))
                            .font(Deck.num(9.5, .semibold)).foregroundStyle(Deck.cyan)
                    }
                }
                .padding(.horizontal, 3).padding(.vertical, 1)
                .background(RoundedRectangle(cornerRadius: 3).fill(Color.black.opacity(0.65)))
            }
        }
        .offset(y: showLabel && !point.id.isEmpty ? (airport ? 12 : 10) : 0)
    }
}

private struct WaypointMark: View {
    let ident: String
    var body: some View {
        VStack(spacing: 3) {
            Rectangle().fill(Deck.magenta).frame(width: 11, height: 11).rotationEffect(.degrees(45))
                .overlay(Rectangle().strokeBorder(Color.black.opacity(0.6), lineWidth: 1).frame(width: 11, height: 11).rotationEffect(.degrees(45)))
            if !ident.isEmpty {
                Text(ident).deckSys(11.5, .bold).foregroundStyle(Deck.magenta)
                    .padding(.horizontal, 4).padding(.vertical, 1)
                    .background(RoundedRectangle(cornerRadius: 3).fill(Color.black.opacity(0.75)))
            }
        }
        .offset(y: ident.isEmpty ? 0 : 9)
    }
}

private struct RangeRing: View {
    let centre: CGPoint
    let radius: CGFloat
    let label: String
    var body: some View {
        Canvas { c, _ in
            guard radius.isFinite, radius > 8, radius < 5000 else { return }
            let rect = CGRect(x: centre.x - radius, y: centre.y - radius, width: radius * 2, height: radius * 2)
            c.stroke(Path(ellipseIn: rect), with: .color(.white.opacity(0.4)), style: StrokeStyle(lineWidth: 1.2, dash: [5, 6]))
            let at = CGPoint(x: centre.x - radius * 0.707, y: centre.y - radius * 0.707)
            c.draw(Text(verbatim: label).font(Deck.num(11, .bold)).foregroundStyle(.white.opacity(0.8)), at: at)
        }
    }
}
