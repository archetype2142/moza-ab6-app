import SwiftUI

/// Play, before a flight: the games on the PC, one card each, with a Start key. The PC's agent sends the list
/// (installed, running) every few seconds while PC Viewer is connected, and starts a game on "LAUNCH:<id>". Once
/// the game sends flight data the page turns into the flight deck by itself.
struct GameShelf: View {
    @Bindable var model: AppModel
    /// Opens the deck without waiting for flight data (the briefing, the EFB, the panel at rest).
    let openDeck: () -> Void

    private var link: SimLink { model.simLink }

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { ctx in
            let now = ctx.date.timeIntervalSinceReferenceDate
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Play")
                            .font(.system(size: 26, weight: .semibold)).foregroundStyle(Theme.ink)
                        Text(subtitle(now))
                            .font(.system(size: 13)).foregroundStyle(Theme.ink3)
                            .fixedSize(horizontal: false, vertical: true)
                        if model.dcsExportMissing {
                            Text(AppModel.dcsExportMissingText)
                                .font(.system(size: 12.5, weight: .medium)).foregroundStyle(Theme.conflict)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    let games = shelf(now)
                    if games.isEmpty {
                        waiting
                    } else {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 300, maximum: 420), spacing: 16, alignment: .top)],
                                  alignment: .leading, spacing: 16) {
                            ForEach(games) { g in card(g, now: now) }
                        }
                    }
                    HStack(spacing: 10) {
                        Button("Open the flight deck") { openDeck() }
                            .buttonStyle(.link).font(.system(size: 12.5))
                        Text("Map, panel and EFB without a flight running.")
                            .font(.system(size: 12)).foregroundStyle(Theme.ink4)
                    }
                }
                .padding(EdgeInsets(top: 28, leading: 30, bottom: 30, trailing: 30))
                .frame(maxWidth: 980, alignment: .leading)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .background(Theme.ground)
    }

    private func listFresh(_ now: Double) -> Bool { !link.games.isEmpty && now - link.gamesAt < 10 }

    private func subtitle(_ now: Double) -> String {
        listFresh(now)
            ? "Start a game on the PC. When the flight begins, this page becomes your flight deck and the stick feels the aircraft."
            : "The games on your PC appear here once PC Viewer is connected to it."
    }

    /// The PC's list while it's fresh (older than 10 s means PC Viewer or the agent went away).
    private func shelf(_ now: Double) -> [PCGame] { listFresh(now) ? link.games : [] }

    private var waiting: some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: "display.and.arrow.down")
                .font(.system(size: 20)).foregroundStyle(Theme.ink3)
                .frame(width: 28)
            VStack(alignment: .leading, spacing: 5) {
                Text("Waiting for the PC").font(.system(size: 14, weight: .semibold)).foregroundStyle(Theme.ink)
                Text("Open the PC's screen in PC Viewer. Its agent lists Microsoft Flight Simulator and DCS World here every few seconds, and starts whichever you pick.")
                    .font(.system(size: 12.5)).foregroundStyle(Theme.ink3)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(18)
        .frame(maxWidth: 620, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Theme.plate))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).strokeBorder(Theme.ruleSoft))
    }

    private enum Phase { case missing, idle, starting, running, flying }

    private func phase(_ g: PCGame, now: Double) -> Phase {
        if !g.installed { return .missing }
        if g.running {
            let d = link.shown
            let mine = d.map { g.id == "dcs" ? $0.isDCS : !$0.isDCS } ?? false
            return link.live && mine && d?.menu != true ? .flying : .running
        }
        if g.starting { return .starting }
        if let t = link.launching[g.id], now - t < 240 { return .starting }
        return .idle
    }

    private func card(_ g: PCGame, now: Double) -> some View {
        let p = phase(g, now: now)
        return VStack(alignment: .leading, spacing: 0) {
            // the game's name set large, no artwork: Trim doesn't borrow the games' logos
            VStack(alignment: .leading, spacing: 4) {
                Text(mark(g)).font(Theme.mono(30, .bold)).foregroundStyle(p == .missing ? Theme.ink4 : Theme.ink)
                    .tracking(-0.5)
                Text(g.name).font(.system(size: 12.5)).foregroundStyle(Theme.ink3).lineLimit(1)
            }
            .padding(.horizontal, 18).padding(.top, 20).padding(.bottom, 18)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                LinearGradient(colors: [Theme.rail, Theme.plate], startPoint: .top, endPoint: .bottom)
            )

            Rectangle().fill(Theme.ruleSoft).frame(height: 1)

            HStack(spacing: 10) {
                stateLabel(p, g)
                Spacer(minLength: 8)
                action(p, g)
            }
            .padding(.horizontal, 18).padding(.vertical, 14)
        }
        .background(Theme.plate)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous)
            .strokeBorder(p == .flying ? Theme.ok.opacity(0.6) : Theme.ruleSoft))
        .accessibilityElement(children: .combine)
    }

    private func mark(_ g: PCGame) -> String {
        switch g.id {
        case "msfs2024": "MSFS 2024"
        case "msfs2020": "MSFS 2020"
        case "dcs": "DCS"
        default: g.name
        }
    }

    @ViewBuilder private func stateLabel(_ p: Phase, _ g: PCGame) -> some View {
        HStack(spacing: 7) {
            switch p {
            case .missing:
                Text("Not installed on the PC").foregroundStyle(Theme.ink4)
            case .idle:
                Circle().fill(Theme.ink4).frame(width: 7, height: 7)
                Text(g.via == "steam" ? "Ready · Steam" : "Ready").foregroundStyle(Theme.ink3)
            case .starting:
                ProgressView().controlSize(.small)
                Text("Starting… loading takes a minute or two").foregroundStyle(Theme.live)
            case .running:
                Circle().fill(Theme.live).frame(width: 7, height: 7)
                Text("Running · waiting for a flight").foregroundStyle(Theme.ink2)
            case .flying:
                Circle().fill(Theme.ok).frame(width: 7, height: 7)
                Text("In flight").foregroundStyle(Theme.ok)
            }
        }
        .font(.system(size: 12.5, weight: .medium))
        .lineLimit(1)
    }

    @ViewBuilder private func action(_ p: Phase, _ g: PCGame) -> some View {
        switch p {
        case .missing:
            EmptyView()
        case .idle:
            Button {
                model.simLink.launching[g.id] = Date.timeIntervalSinceReferenceDate
                model.simEvent("LAUNCH:\(g.id)", 0)
            } label: {
                Label("Start", systemImage: "play.fill").font(.system(size: 13, weight: .semibold))
            }
            .buttonStyle(.borderedProminent).tint(Theme.live).foregroundStyle(Theme.stripInk)
            .controlSize(.large)
        case .starting:
            EmptyView()
        case .running, .flying:
            Button("Open deck") { openDeck() }
                .controlSize(.large)
        }
    }
}
