import SwiftUI

extension ActionKind {
    var stripColor: Color {
        switch self {
        case .joystick: Theme.stripPC
        case .key: Theme.stripKey
        case .mouse: Theme.stripMouse
        case .macro: Theme.stripMacro
        case .sim: Theme.stripSim
        }
    }
}

/// One strip. Four states and nothing else:
/// unbound (dashed outline: the button goes to games as a joystick button), bound (filled with its kind's
/// colour), live (slid out of the rack, amber, while held), clash (vermilion border: same key as another).
struct StripView: View {
    let code: String
    let name: String
    let action: ButtonAction
    let pressed: Bool
    var selected = false
    var clash = false

    private var bound: Bool { action != .joystick }

    var body: some View {
        HStack(spacing: 0) {
            Text(code)
                .font(Theme.mono(12, .semibold))
                .frame(width: 44, alignment: .leading)
            Text(name.isEmpty ? "Unnamed" : name)
                .font(.system(size: 12.5, weight: .medium))
                .opacity(name.isEmpty ? 0.55 : 1)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(clash ? "clash · \(action.summary)" : action.summary)
                .font(Theme.mono(11.5, bound ? .semibold : .regular))
                .lineLimit(1)
                .truncationMode(.middle)
                .opacity(bound || pressed ? 0.95 : 0.55)
                .frame(maxWidth: 170, alignment: .trailing)
        }
        .foregroundStyle(pressed || bound ? Theme.stripInk : Theme.ink2)
        .padding(.horizontal, 12)
        .frame(height: 32)
        .background {
            RoundedRectangle(cornerRadius: 3)
                .fill(pressed ? Theme.live : (bound ? action.kind.stripColor : Theme.rail))
        }
        .overlay {
            RoundedRectangle(cornerRadius: 3)
                .strokeBorder(clash ? Theme.conflict : (pressed ? Theme.live : (bound ? .clear : Theme.rule)),
                              style: StrokeStyle(lineWidth: clash ? 2 : 1, dash: bound || pressed || clash ? [] : [4, 3]))
        }
        .overlay {
            if selected {
                RoundedRectangle(cornerRadius: 5).strokeBorder(Theme.ink, lineWidth: 2).padding(-3)
            }
        }
        .shadow(color: .black.opacity(pressed ? 0.55 : 0), radius: 6, x: 0, y: 3)
        .offset(x: pressed ? -18 : 0)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(code) \(name)")
        .accessibilityValue(pressed ? "Held, \(action.summary)" : action.summary)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// The Live page's bay: every control found, doing what the active profile says.
struct ButtonRack: View {
    var model: AppModel
    @AppStorage("trim.rackShowsStick") private var showStick = true

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center) {
                RackModePicker(showStick: $showStick)
                Spacer()
                Text(countText)
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.ink3)
            }
            .padding(.horizontal, 22)

            if showStick {
                ScrollView {
                    StickMap(model: model, onSelect: { model.teachOne($0) }).padding(.horizontal, 22)
                }
            } else if model.knownButtons.isEmpty {
                EmptyRack(connected: model.connected)
                    .padding(.horizontal, 22)
                Spacer()
            } else {
                ScrollView {
                    LazyVStack(spacing: 4) {
                        ForEach(model.knownButtons, id: \.self) { n in
                            StripView(code: Control.code(n), name: model.name(ofButton: n), action: model.action(for: n),
                                      pressed: model.isPressed(n))
                        }
                    }
                    .padding(.vertical, 8)
                    .padding(.leading, 26).padding(.trailing, 8)
                    .animation(.spring(response: 0.18, dampingFraction: 0.78), value: model.state.buttons.0)
                    .animation(.spring(response: 0.18, dampingFraction: 0.78), value: model.state.buttons.1)
                    .animation(.spring(response: 0.18, dampingFraction: 0.78), value: model.state.hat)
                }
                .background(Theme.well)
                .clipShape(RoundedRectangle(cornerRadius: 6))
                .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.ruleSoft))
                .padding(.horizontal, 14)
                Text("New buttons join the rack the first time you press them. Program them on the Buttons page (⌘2).")
                    .font(.system(size: 11.5))
                    .foregroundStyle(Theme.ink4)
                    .padding(.horizontal, 22)
            }
        }
        .padding(.vertical, 22)
        .background(Theme.ground)
    }

    private var countText: String {
        let n = model.knownButtons.count, p = model.state.pressed.count
        let found = n == 1 ? "1 found" : "\(n) found"
        return p > 0 ? "\(found) · \(p) held" : found
    }
}

/// Stick drawing or strip list, as two small strips.
struct RackModePicker: View {
    @Binding var showStick: Bool

    var body: some View {
        HStack(spacing: 4) {
            seg("Stick", true)
            seg("List", false)
        }
    }

    private func seg(_ t: String, _ v: Bool) -> some View {
        let on = showStick == v
        return Button { showStick = v } label: {
            Text(t)
                .font(.system(size: 11.5, weight: on ? .semibold : .regular))
                .foregroundStyle(on ? Theme.stripInk : Theme.ink2)
                .padding(.horizontal, 10).frame(height: 22)
                .background(RoundedRectangle(cornerRadius: 3).fill(on ? Theme.ink2 : Theme.rail))
                .overlay(RoundedRectangle(cornerRadius: 3).strokeBorder(on ? .clear : Theme.rule))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}

struct EmptyRack: View {
    let connected: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(connected ? "Press any button on the stick" : "Waiting for the stick")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Theme.ink)
            Text(connected
                 ? "Each button gets a strip here the first time you press it: the trigger, the hat, the switches on the grip and the 8 on the base."
                 : "Buttons show up here as you press them once the AB6 is connected.")
                .font(.system(size: 12.5))
                .foregroundStyle(Theme.ink3)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(Theme.rule, style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
    }
}
