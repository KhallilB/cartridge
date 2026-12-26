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
      ScrollViewReader { scroll in
        ScrollView {
          VStack(alignment: .leading, spacing: 8) {
            if controls.isNotKept { Text("Your changes couldn't be saved.") }
            ForEach(menu.rows.dropFirst(), id: \.self) { row($0) }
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
    case .reset: Button("Reset") { menu.reset() }.buttonStyle(.bordered).controlSize(.large)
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
