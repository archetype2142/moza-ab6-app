import AppKit
import SwiftUI

@main
struct TrimApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) var delegate
    @State private var model = AppModel.shared

    var body: some Scene {
        Window("Trim", id: "main") {
            MainView(model: model)
                .frame(minWidth: 980, minHeight: 640)
                .preferredColorScheme(.dark)
        }
        .defaultSize(width: 1280, height: 820)
        .windowToolbarStyle(.unifiedCompact)
        .commands {
            CommandGroup(after: .toolbar) {
                Button("Stop Force") { model.haltForce() }
                    .keyboardShortcut(".", modifiers: .command)
                Button("Resume Force") { model.resumeForce() }
                    .disabled(!model.forceHalted)
            }
        }

        // the flight deck on its own, for a second screen
        Window("Flight deck", id: "deck") {
            SimView(model: model, inWindow: true)
                .frame(minWidth: 1100, minHeight: 700)
                .preferredColorScheme(.dark)
        }
        .defaultSize(width: 1440, height: 900)
        .windowToolbarStyle(.unifiedCompact)

        MenuBarExtra {
            MenuBarContent(model: model)
        } label: {
            Image(systemName: model.forceOn ? "gamecontroller.fill" : "gamecontroller")
        }
        .menuBarExtraStyle(.window)
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var signalSources: [DispatchSourceSignal] = []

    func applicationDidFinishLaunching(_ notification: Notification) {
        // A kill, a logout or Ctrl-C skips applicationWillTerminate: catch those too, so the base never keeps
        // a spring or a push running with nothing in charge of it.
        for sig in [SIGTERM, SIGINT, SIGHUP] {
            signal(sig, SIG_IGN)
            let src = DispatchSource.makeSignalSource(signal: sig, queue: .main)
            src.setEventHandler {
                MainActor.assumeIsolated { AppModel.shared.bridge.shutdown() }
                exit(0)
            }
            src.resume()
            signalSources.append(src)
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    func applicationWillTerminate(_ notification: Notification) {
        // never leave the motors holding a force with nothing in charge of them
        MainActor.assumeIsolated { AppModel.shared.bridge.shutdown() }
    }
}

enum Section: String, CaseIterable, Identifiable {
    case live = "Live", buttons = "Buttons", force = "Force", lights = "Lights", sim = "Play", fly = "Practice"
    var id: String { rawValue }
    var icon: String {
        switch self {
        case .live: "scope"
        case .buttons: "list.bullet.rectangle"
        case .force: "dial.medium"
        case .lights: "lightbulb"
        case .sim: "play.circle"
        case .fly: "airplane"
        }
    }
}

struct MainView: View {
    var model: AppModel
    @State private var section: Section? = .live

    var body: some View {
        NavigationSplitView {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(Section.allCases.enumerated()), id: \.element) { i, s in
                    SidebarRow(section: s, selected: (section ?? .live) == s) { section = s }
                        .keyboardShortcut(KeyEquivalent(Character(String(i + 1))), modifiers: .command)
                }
                Spacer()
                DeviceStatus(model: model)
            }
            .padding(.horizontal, 10)
            .padding(.top, 8)
            .navigationSplitViewColumnWidth(min: 190, ideal: 200, max: 240)
        } detail: {
            Group {
                switch section ?? .live {
                case .live: LiveView(model: model)
                case .buttons: ButtonsView(model: model)
                case .force: ForceView(model: model)
                case .lights: LightsView(model: model)
                case .sim: SimView(model: model)
                case .fly:
                    switch model.practiceMode {
                    case .fly: FlyView(model: model)
                    case .drive: DrivePage(model: model)
                    }
                }
            }
            .onChange(of: model.openPractice) { section = .fly }
            .onAppear {
                // for screenshots of a test copy: TRIM_PAGE=drive opens Drive (TRIM_DRIVE_START=1 starts it)
                let env = ProcessInfo.processInfo.environment
                if env["TRIM_PAGE"] == "drive" {
                    model.practiceMode = .drive
                    section = .fly
                    if env["TRIM_DRIVE_START"] == "1" {
                        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { model.driver.start() }
                    }
                }
            }
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    if model.forceHalted {
                        Button { model.resumeForce() } label: {
                            Label("Resume force", systemImage: "play.fill")
                                .labelStyle(.titleAndIcon)
                        }
                        .help("Let the base make force again")
                    } else {
                        Button { model.haltForce() } label: {
                            Label("Stop force", systemImage: "stop.fill")
                                .labelStyle(.titleAndIcon)
                                .foregroundStyle(Theme.stop)
                        }
                        .help("Emergency stop (⌘.): the base stops all force at once and the stick goes loose")
                        .disabled(!model.serialReady)
                    }
                }
            }
            .navigationTitle(section?.rawValue ?? "Trim")
        }
    }
}

/// A sidebar row. Selection is a raised graphite plate with an amber icon, not the system accent colour.
struct SidebarRow: View {
    let section: Section
    let selected: Bool
    let action: () -> Void
    @State private var hover = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 9) {
                Image(systemName: section.icon)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(selected ? Theme.live : Theme.ink3)
                    .frame(width: 18)
                Text(section.rawValue)
                    .font(.system(size: 13, weight: selected ? .semibold : .regular))
                    .foregroundStyle(selected ? Theme.ink : Theme.ink2)
                Spacer()
            }
            .padding(.horizontal, 10)
            .frame(height: 30)
            .background(RoundedRectangle(cornerRadius: 6).fill(selected ? Theme.plate : (hover ? Theme.rail : .clear)))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(selected ? Theme.rule : .clear))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hover = $0 }
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// Bottom of the sidebar: is the stick there, and is it talking.
struct DeviceStatus: View {
    var model: AppModel
    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            Circle()
                .fill(model.connected ? Theme.ok : Theme.ink4)
                .frame(width: 7, height: 7)
                .padding(.top, 4)
            VStack(alignment: .leading, spacing: 2) {
                Text(model.connected ? "AB6 + MHG connected" : "No stick")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(Theme.ink2)
                if model.connected {
                    Text("USB · \(model.reportsPerSecond) reports/s")
                        .font(Theme.mono(10.5))
                        .foregroundStyle(Theme.ink3)
                    Text(model.forceHalted ? "Force stopped" : (model.forceOn ? "Trim effects on" : "Base force on"))
                        .font(Theme.mono(10.5))
                        .foregroundStyle(model.forceHalted ? Theme.conflict : (model.forceOn ? Theme.live : Theme.ink3))
                }
            }
            Spacer(minLength: 0)
        }
        .padding(12)
    }
}

struct MenuBarContent: View {
    @Bindable var model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 12) {
                StickPlot(model: model, compact: true).frame(width: 84, height: 84)
                VStack(alignment: .leading, spacing: 4) {
                    Text(model.connected ? "AB6 + MHG" : "No stick").font(.system(size: 13, weight: .semibold))
                    Text(model.connected ? "\(model.reportsPerSecond) reports/s" : "Plug in the AB6")
                        .font(Theme.mono(11)).foregroundStyle(.secondary)
                }
            }
            Divider()
            HStack(spacing: 8) {
                Circle().fill(model.simLink.live ? Theme.ok : Color.secondary.opacity(0.5)).frame(width: 7, height: 7)
                if model.simLink.live, let d = model.simLink.shown {
                    Text(String(format: "%@  %.0f kt  %.1f G%@", d.isDCS ? "DCS" : "MSFS", d.ias, d.g, d.autopilot ? "  AP" : ""))
                        .font(Theme.mono(11))
                } else {
                    Text("No game running").font(.system(size: 12)).foregroundStyle(.secondary)
                }
                Spacer()
                Toggle("Feel", isOn: $model.feelSim).toggleStyle(.switch).controlSize(.mini).labelsHidden()
                    .help("Feel the game: the flight drives the stick")
            }
            HStack {
                Text("Strength").font(.system(size: 12))
                Slider(value: Binding(get: { Double(model.base[.overall] ?? 0) / 100 },
                                      set: { model.setBase(.overall, Int(($0 * 100).rounded())) }), in: 0...1)
                    .disabled(!model.serialReady)
                Text("\(model.base[.overall] ?? 0)%").font(Theme.mono(11)).frame(width: 38, alignment: .trailing)
            }
            if model.forceHalted {
                Button { model.resumeForce() } label: { Label("Resume force", systemImage: "play.fill") }
            } else {
                Button(role: .destructive) { model.haltForce() } label: { Label("Stop force", systemImage: "stop.fill") }
                    .disabled(!model.serialReady)
            }
            Divider()
            HStack {
                Button("Open Trim") { openWindow(id: "main"); NSApp.activate() }
                Spacer()
                Button("Quit") { NSApp.terminate(nil) }
            }
        }
        .padding(14)
        .frame(width: 280)
    }
}
