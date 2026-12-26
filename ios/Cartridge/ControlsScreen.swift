import CartridgeKit
import SwiftUI

extension Color {
  /// The controller's own teal.
  static let lead = Color(
    .sRGBLinear, red: Double(Scheme.all[0].film.x), green: Double(Scheme.all[0].film.y),
    blue: Double(Scheme.all[0].film.z))
}

/// The Controls screen, over the game's own area. `ControlsMenu` decides what is on it.
struct ControlsScreen: View {
  let menu: ControlsMenu
  @Bindable var controls: ControlsKeeper
  let isAttached: Bool

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Text("Controls").font(.headline).accessibilityAddTraits(.isHeader)
        Spacer()
        marked(.done, Button("Done") { menu.close() }.buttonStyle(.bordered).controlSize(.large))
      }
      .padding(.horizontal, 12)
      .padding(.vertical, 4)
      if let swap = menu.swap { news(swap) }
      ScrollViewReader { scroll in
        ScrollView {
          VStack(alignment: .leading, spacing: 8) {
            if controls.isNotKept { Text("Your changes couldn't be saved.") }
            if controls.isNotRead { Text("Your control settings couldn't be read, so these are the defaults.") }
            ForEach(menu.rows.dropFirst(), id: \.self) { row($0) }
            if menu.controller == nil { Text("Connect a controller to change its buttons.").font(.footnote) }
          }
          .padding(12)
        }
        .onChange(of: menu.focus) { scroll.scrollTo(menu.focus) }
      }
    }
    .background(.black.opacity(0.94))
    .tint(.lead)
  }

  @ViewBuilder private func row(_ row: ControlsMenu.Row) -> some View {
    switch row {
    case .size: slider("Size", row)
    case .height:
      VStack(alignment: .leading, spacing: 4) {
        slider("Height", row)
        if menu.range(row) == nil { Text("Smaller keys leave room to move them.").font(.footnote) }
      }
    case .haptics: marked(row, Toggle("Haptics", isOn: $controls.settings.haptics))
    case .xbox:
      Text(menu.controller?.kind ?? "").font(.headline).padding(.top, 8)
      marked(row, Toggle("Xbox order", isOn: Binding { menu.isXboxOrder } set: { menu.isXboxOrder = $0 }))
    case .button(let job): marked(row, change(job))
    case .reset: marked(row, Button("Reset") { menu.reset() }.buttonStyle(.bordered).controlSize(.large))
    // It stays at the top, above what scrolls.
    case .done: EmptyView()
    }
  }

  private func slider(_ name: String, _ row: ControlsMenu.Row) -> some View {
    let range = menu.range(row)
    return HStack {
      Text(name).frame(minWidth: 56, alignment: .leading).accessibilityHidden(true)
      Slider(value: Binding { menu.value(row) } set: { menu.set(row, to: $0) }, in: range ?? 0...1)
        .accessibilityLabel(name)
        .disabled(range == nil)
    }
    .frame(minHeight: 44)
    .padding(.horizontal, 6)
  }

  @ViewBuilder private func change(_ job: ControllerMap.Job) -> some View {
    let title = ControlsMenu.title(job)
    if menu.waiting == job {
      HStack {
        Text("Press a button for \(title)").frame(maxWidth: .infinity, alignment: .leading)
        Button("Cancel") { menu.cancel() }.buttonStyle(.bordered).controlSize(.large)
      }
    } else {
      let button = menu.button(for: job)
      Button {
        menu.choose(job)
      } label: {
        HStack {
          Text(title).frame(maxWidth: .infinity, alignment: .leading)
          mark(button)
        }
        .frame(minHeight: 32)
        .contentShape(.rect)
      }
      .buttonStyle(.plain)
      .accessibilityLabel(title)
      .accessibilityValue(button.map(menu.name) ?? "No button")
    }
  }

  private func mark(_ button: PadButton?) -> Text {
    guard let button else { return Text("None") }
    return menu.controller?.marks[button].map { Text(Image(systemName: $0)) } ?? Text(menu.name(button))
  }

  private func news(_ swap: ControlsMenu.Swap) -> some View {
    let had = ControlsMenu.title(swap.had)
    return Text("\(mark(swap.button)) was \(had). \(had) is now on \(mark(swap.nowOn)).")
      .font(.subheadline)
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.horizontal, 18)
      .accessibilityLabel(menu.words(for: swap))
      .onChange(of: swap, initial: true) { AccessibilityNotification.Announcement(menu.words(for: swap)).post() }
  }

  /// The focus mark a controller moves: an outline, so it isn't colour alone.
  private func marked(_ row: ControlsMenu.Row, _ view: some View) -> some View {
    let isFocused = isAttached && menu.focus == row
    return view
      .padding(6)
      .overlay { if isFocused { RoundedRectangle(cornerRadius: 8).stroke(Color.lead, lineWidth: 3) } }
      .accessibilityAddTraits(isFocused ? .isSelected : [])
      .id(row)
  }
}
