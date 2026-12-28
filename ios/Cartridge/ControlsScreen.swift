import CartridgeKit
import SwiftUI

extension Color {
  /// The controller's own teal.
  static let lead = Color(
    .sRGBLinear, red: Double(Scheme.all[0].film.x), green: Double(Scheme.all[0].film.y),
    blue: Double(Scheme.all[0].film.z))
}

extension View {
  /// White words on the body's own teal, solid so that they can be read over any picture.
  func slab() -> some View {
    let body = Scheme.all[0].body
    return buttonStyle(.borderedProminent).controlSize(.large)
      .tint(Color(.sRGBLinear, red: Double(body.x), green: Double(body.y), blue: Double(body.z)))
  }
}

extension ControlsKeeper {
  /// What went wrong with the settings, for the Controls screen.
  var messages: [String] {
    (isNotKept ? ["Your changes couldn't be saved."] : [])
      + (isNotRead ? ["Your control settings couldn't be read, so these are the defaults."] : [])
  }
}

/// The Controls screen, over the game or the whole screen. `ControlsMenu` decides what is on it.
struct ControlsScreen: View {
  let menu: ControlsMenu
  @Bindable var controls: ControlsKeeper
  let isAttached: Bool
  /// The screen's unsafe edges, when this covers all of it.
  let margins: EdgeInsets
  let onOpenGame: () -> Void
  @Environment(\.dynamicTypeSize) private var textSize
  @State private var hasMore = false
  @AccessibilityFocusState private var isAtTitle: Bool

  var body: some View {
    VStack(spacing: 0) {
      HStack {
        Text("Controls").font(.headline).lineLimit(1).minimumScaleFactor(0.5).accessibilityAddTraits(.isHeader)
          .accessibilityFocused($isAtTitle)
        Spacer()
        let done = Button("Done") { menu.close() }.lineLimit(1).fixedSize()
        marked(.done, done.slab()).layoutPriority(1)
      }
      .padding(.horizontal, 12)
      .padding(.vertical, 4)
      // Large text would squeeze the list, so there the messages scroll with it.
      if !textSize.isAccessibilitySize { messages.padding(.horizontal, 18) }
      ScrollViewReader { scroll in
        ScrollView {
          VStack(alignment: .leading, spacing: 8) {
            if textSize.isAccessibilitySize { messages.padding(.horizontal, 6) }
            Button("Open a game", action: onOpenGame).slab().padding(.horizontal, 6)
            ForEach(menu.rows.dropFirst(), id: \.self) { row($0) }
            if menu.controller == nil { Text("Connect a controller to change its buttons.").font(.footnote) }
          }
          .padding(12)
        }
        .onChange(of: menu.focus) { follow(scroll) }
        .onChange(of: menu.waiting) { follow(scroll) }
        .onChange(of: menu.isNewsInView ? menu.swaps : []) { follow(scroll) }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { _ in follow(scroll) }
        .onScrollGeometryChange(for: Bool.self) { $0.visibleRect.maxY < $0.contentSize.height - 1 } action: {
          hasMore = $1
        }
        .overlay(alignment: .bottom) {
          if hasMore, menu.controller == nil {
            Image(systemName: "chevron.compact.down").font(.largeTitle).accessibilityLabel("More below")
              .frame(maxWidth: .infinity).background(.black, ignoresSafeAreaEdges: .vertical).allowsHitTesting(false)
          }
        }
      }
    }
    .padding(margins)
    #if DEBUG
      // The tests' own controller buttons lie along the top and bottom.
      .padding(isAttached ? PretendController.clearance : EdgeInsets())
    #endif
    // Beside it lies the camera's column on a folded iPhone Duo.
    .background(.black, ignoresSafeAreaEdges: .vertical)
    .tint(.lead)
    .onAppear { isAtTitle = true }
  }

  /// A controller's focused row stays in view as news takes room or a row grows. Fingers scroll for themselves.
  /// News that scrolls with the rows comes first, until the next push.
  private func follow(_ scroll: ScrollViewProxy) {
    guard isAttached else { return }
    if textSize.isAccessibilitySize, menu.isNewsInView, let news = menu.swaps.first {
      scroll.scrollTo(news.had, anchor: .top)
    } else {
      scroll.scrollTo(menu.focus)
    }
  }

  private var messages: some View {
    Group {
      ForEach(controls.messages, id: \.self) { Text($0) }
      ForEach(menu.swaps, id: \.had) { news($0) }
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
      marked(row, reset.slab())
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
      let place = textSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
      place {
        Text("Press a button for \(title)").frame(maxWidth: .infinity, alignment: .leading)
        Button("Cancel") { menu.cancel() }.slab()
      }
    } else {
      let button = menu.button(for: job)
      Button {
        menu.choose(job)
      } label: {
        HStack {
          Text(title).frame(maxWidth: .infinity, alignment: .leading)
          // Apple's audit calls a symbol inside a Text cut off.
          if let button, let symbol = menu.controller?.marks[button] { Image(systemName: symbol) } else { mark(button) }
        }
        .frame(minHeight: 44)
        .contentShape(.rect)
      }
      .buttonStyle(.plain)
      .accessibilityLabel(title)
      // VoiceOver says "button" for the row itself.
      .accessibilityValue(button.map { menu.name($0).replacing(" Button", with: "") } ?? "None")
    }
  }

  private func mark(_ button: PadButton?) -> Text {
    guard let button else { return Text("None") }
    return menu.controller?.marks[button].map { Text(Image(systemName: $0)) } ?? Text(menu.name(button))
  }

  private func news(_ swap: ControlsMenu.Swap) -> some View {
    let had = ControlsMenu.title(swap.had)
    let now = swap.nowOn.map { Text("is now on \(mark($0))") } ?? Text("has no button now")
    let missing = Text("\(had) had no button on this controller, so \(had) \(now).")
    return (swap.button.map { Text("\(mark($0)) was \(had). \(had) \(now).") } ?? missing)
      .font(.subheadline)
      .frame(maxWidth: .infinity, alignment: .leading)
      .accessibilityLabel(menu.words(for: swap))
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
