import CartridgeKit
import SwiftUI

extension Color {
  /// The controller's own teal.
  static let lead = Color(
    .sRGBLinear, red: Double(Scheme.all[0].film.x), green: Double(Scheme.all[0].film.y),
    blue: Double(Scheme.all[0].film.z))
}

/// The Controls screen, over the game or the whole screen. `ControlsMenu` decides what is on it.
struct ControlsScreen: View {
  let menu: ControlsMenu
  @Bindable var controls: ControlsKeeper
  let isAttached: Bool
  /// The screen's unsafe edges, when this covers all of it.
  let margins: EdgeInsets
  @Environment(\.dynamicTypeSize) private var textSize
  @State private var hasMore = false

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Text("Controls").font(.headline).lineLimit(1).minimumScaleFactor(0.5).accessibilityAddTraits(.isHeader)
        Spacer()
        let done = Button("Done") { menu.close() }.lineLimit(1).fixedSize()
        marked(.done, done.buttonStyle(.bordered).controlSize(.large)).layoutPriority(1)
      }
      .padding(.horizontal, 12)
      .padding(.vertical, 4)
      // Large text would squeeze the list, so there the messages scroll with it.
      if !textSize.isAccessibilitySize { messages.padding(.horizontal, 18) }
      ScrollViewReader { scroll in
        ScrollView {
          VStack(alignment: .leading, spacing: 8) {
            if textSize.isAccessibilitySize { messages.padding(.horizontal, 6) }
            ForEach(menu.rows.dropFirst(), id: \.self) { row($0) }
            if menu.controller == nil { Text("Connect a controller to change its buttons.").font(.footnote) }
          }
          .padding(12)
        }
        .onChange(of: menu.focus) { follow(scroll) }
        .onChange(of: menu.waiting) { follow(scroll) }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { _ in follow(scroll) }
        .onScrollGeometryChange(for: Bool.self) { $0.visibleRect.maxY < $0.contentSize.height - 1 } action: {
          hasMore = $1
        }
        .overlay(alignment: .bottom) {
          if hasMore, menu.controller == nil {
            Image(systemName: "chevron.compact.down").font(.largeTitle).accessibilityLabel("More below")
              .frame(maxWidth: .infinity).background(.black).allowsHitTesting(false)
          }
        }
      }
    }
    .padding(margins)
    #if DEBUG
      // The tests' own controller buttons lie along the top and bottom.
      .padding(isAttached ? PretendController.clearance : EdgeInsets())
    #endif
    .background(.black.opacity(0.94))
    .tint(.lead)
  }

  /// A controller's focused row stays in view as news takes room or a row grows. Fingers scroll for themselves.
  private func follow(_ scroll: ScrollViewProxy) {
    if isAttached { scroll.scrollTo(menu.focus) }
  }

  private var messages: some View {
    Group {
      if controls.isNotKept { Text("Your changes couldn't be saved.") }
      if controls.isNotRead { Text("Your control settings couldn't be read, so these are the defaults.") }
      ForEach(menu.swaps, id: \.button) { news($0) }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }

  @ViewBuilder private func row(_ row: ControlsMenu.Row) -> some View {
    switch row {
    case .size: slider("Size", row)
    case .height:
      VStack(alignment: .leading, spacing: 4) {
        slider("Height", row)
        if menu.range(row) == nil { Text("Smaller keys leave room to move them.").font(.footnote) }
      }
    case .haptics:
      marked(row, Toggle("Haptics", isOn: Binding { controls.settings.haptics } set: {
        (menu.focus, controls.settings.haptics) = (row, $0)
      }))
    case .xbox:
      Text(menu.controller?.kind ?? "").font(.headline).padding(.top, 8).accessibilityAddTraits(.isHeader)
      marked(row, Toggle("Xbox order", isOn: Binding { menu.isXboxOrder } set: {
        (menu.focus, menu.isXboxOrder) = (row, $0)
      }))
    case .button(let job): marked(row, change(job))
    case .reset:
      let reset = Button("Reset") {
        menu.focus = row
        menu.reset()
      }
      marked(row, reset.buttonStyle(.bordered).controlSize(.large))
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
        .frame(minHeight: 44)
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
    let now = swap.nowOn.map { Text("is now on \(mark($0))") } ?? Text("has no button now")
    return Text("\(mark(swap.button)) was \(had). \(had) \(now).")
      .font(.subheadline)
      .frame(maxWidth: .infinity, alignment: .leading)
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
