import CartridgeKit
import SwiftUI
import UniformTypeIdentifiers

struct GameScreen: View {
  static let gameTypes: [UTType] = [UTType(filenameExtension: "gba"), .data].compactMap { $0 }
  @Bindable var player: Player

  var body: some View {
    ZStack {
      Color.black.ignoresSafeArea()
      switch player.state {
      case .opening: ProgressView()
      case .noGames:
        VStack(spacing: 20) {
          Text("No games yet").font(.title2)
          Button("Open a game") { player.isPickingGame = true }.slab()
        }
        .padding(32)
      case .failed(let words):
        VStack(spacing: 20) {
          Text(words).multilineTextAlignment(.center)
          Button("Try again") { Task { await player.open() } }.slab()
          Button("Open a game") { player.isPickingGame = true }.slab()
          #if DEBUG
            RunningLinks(player: player)
          #endif
        }
        .padding(32)
      case .open(let session, let picture): OpenGame(player: player, session: session, picture: picture)
      }
    }
    .statusBarHidden()
    // Hiding the bars as well would let one swipe leave the game.
    .defersSystemGestures(on: .all)
    .fileImporter(isPresented: $player.isPickingGame, allowedContentTypes: Self.gameTypes) { result in
      switch result {
      case .success(let url): Task { await player.pick(url: url) }
      case .failure(let error):
        if (error as? CocoaError)?.code != .userCancelled { player.importError = "That game couldn't be opened." }
      }
    }
    .alert(
      "Couldn't open game",
      isPresented: Binding { player.importError != nil } set: { if !$0 { player.importError = nil } }
    ) {
      Button("OK", role: .cancel) { player.importError = nil }
    } message: {
      Text(player.importError ?? "")
    }
  }
}

private struct OpenGame: View {
  let player: Player
  let session: GameSession
  let picture: GamePicture
  @State private var areKeysDown = false
  @Environment(\.dynamicTypeSize) private var textSize
  @Environment(\.isCalm) private var isCalm
  @AccessibilityFocusState private var isAtControls: Bool
  private var isAttached: Bool { player.controllers.active != nil }

  var body: some View {
    GeometryReader { room in
      let safe = room.safeAreaInsets
      let size = CGSize(
        width: room.size.width + safe.leading + safe.trailing, height: room.size.height + safe.top + safe.bottom)
      let settings = player.controls.settings
      let keys = size.width > size.height ? settings.sideways : settings.upright
      let layout = ControllerLayout(
        size: size,
        safeArea: Insets(top: safe.top, leading: safe.leading, bottom: safe.bottom, trailing: safe.trailing),
        scale: keys.size, lift: keys.height)
      // With no keys to keep in view, or large text, Controls takes the whole screen.
      let isCovered = player.menu.isOpen && (isAttached || textSize.isAccessibilitySize)
      // The game waits for the keys to go down before it takes their room.
      let frame = isAttached && areKeysDown ? layout.attachedGameFrame : layout.gameFrame
      ZStack {
        ControllerView(
          player: player, layout: layout, size: size, window: player.window, isAttached: isAttached,
          isDockShown: isAttached && player.cartridge.isPeeking, areKeysDown: $areKeysDown)
        TouchPad(
          player: player, layout: layout, isAttached: isAttached, isPlaying: session.state == .playing,
          isMenuOpen: player.menu.isOpen, isCovered: isCovered)
        GameView(picture: picture, frame: frame, report: report)
        Group {
          // As it comes out, the game's screen goes dark.
          if player.cartridge.isUp { Color.black.opacity(0.9).allowsHitTesting(false).transition(.opacity) }
          if textSize.isAccessibilitySize, let notice = session.notice {
            news(notice)
              .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
              .background { if session.state != .playing { Color.black.opacity(0.7).allowsHitTesting(false) } }
          } else {
            VStack(spacing: 0) {
              if let notice = session.notice { news(notice) }
              if case .paused(let reason) = session.state, !player.menu.isOpen {
                paused(reason)
              } else if session.notice != nil {
                Spacer(minLength: 0)
              }
            }
          }
        }
        .frame(width: frame.width, height: frame.height)
        .position(x: frame.midX, y: frame.midY)
        if player.menu.isOpen {
          let area = isCovered ? CGRect(origin: .zero, size: size) : frame
          ControlsScreen(
            menu: player.menu, controls: player.controls, isAttached: isAttached,
            margins: isCovered ? safe : EdgeInsets(), onOpenGame: { player.switchToGamePicker() })
            .frame(width: area.width, height: area.height)
            .position(x: area.midX, y: area.midY)
        }
      }
      .ignoresSafeArea()
      .onChange(of: layout, initial: true) {
        player.cartridge.cancelPull()
        player.menu.room = ControlsMenu.Room(layout)
        #if DEBUG || METER
          Meter.shared?.count { [isSideways = size.width > size.height] in $0.turn(isSideways: isSideways) }
        #endif
      }
    }
    #if DEBUG
      .transaction { if $0.animation != nil { player.fades += 1 } }
    #endif
    .animation(isCalm ? nil : .easeOut(duration: 0.2), value: player.cartridge.isUp)
    .onChange(of: isAttached) { player.cartridge.controllerChanged() }
    .onChange(of: player.controls.settings.haptics) { player.haptics.isOn = $1 }
    .alert(
      player.hasSave ? "Start again from your last save?" : "Start again from the beginning?",
      isPresented: Binding { player.isAsking } set: { if !$0 { player.keepPlaying() } }
    ) {
      Button("Keep playing", role: .cancel) { player.keepPlaying() }.keyboardShortcut(.defaultAction)
      Button("Start again", role: .destructive) { player.startAgain() }
    } message: {
      if player.isSaveWhole {
        Text(player.hasSave ? "Anything since that save is lost." : "Everything so far is lost.")
      } else {
        Text("The game may still be saving, and that save could be lost. Keep playing for a few seconds first.")
      }
    }
    .onChange(of: session.state, initial: true) { player.follow() }
    .onChange(of: player.sayings, initial: true) { player.tell() }
    .onChange(of: player.menu.isOpen) { isAtControls = !$1 }
    #if DEBUG
      .overlay { PretendController(player: player) }
      .overlay { PretendVoiceOver() }
    #endif
  }

  private var report: () -> String? {
    #if DEBUG
      { player.report }
    #else
      { nil }
    #endif
  }

  /// Large words shrink, so that Controls stays in the game's area.
  private func paused(_ reason: PauseReason) -> some View {
    VStack(spacing: 4) {
      VStack(spacing: 8) {
        Text(words(reason)).font(.title3.bold())
        if !player.isAsking { Text(hint(reason)).font(.subheadline) }
      }
      .multilineTextAlignment(.center)
      .minimumScaleFactor(0.4)
      .padding(8)
      .background(.black, in: .rect(cornerRadius: 12))
      .accessibilityElement(children: .combine)
      .allowsHitTesting(false)
      if player.canOpenControls {
        Button("Controls") { player.menu.open() }.slab()
          .layoutPriority(1)
          .accessibilityFocused($isAtControls)
      }
      #if DEBUG || METER
        MeterButtons()
      #endif
    }
    .padding(8)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background { Color.black.opacity(0.7).allowsHitTesting(false) }
  }

  private func hint(_ reason: PauseReason) -> String {
    if reason == .out { return "Press the cartridge in." }
    // Beside a controller the first tap only brings the dock up.
    return isAttached && !player.cartridge.isPeeking ? "Press A to play on." : "Tap the screen or press A to play on."
  }

  private func words(_ reason: PauseReason) -> String {
    reason == .controllerLeft ? "Paused. Your controller disconnected." : "Paused"
  }

  /// Large words take the game's whole area, and scroll there.
  private func news(_ notice: GameSession.Notice) -> some View {
    let isLarge = textSize.isAccessibilitySize
    let place = isLarge ? AnyLayout(VStackLayout()) : AnyLayout(HStackLayout())
    let message = Text(notice.words).font(.subheadline).frame(maxWidth: .infinity, alignment: .leading)
    return place {
      if isLarge || session.state != .playing { ScrollView { message } } else { message }
      Button("OK") { session.dismiss(notice) }.slab()
    }
    .padding(12)
    .background(.black, in: .rect(cornerRadius: 12))
    .padding(8)
  }
}

extension GameSession.Notice {
  var words: String {
    switch self {
    case .saveSetAside: "Your save was damaged, so you may have lost some progress. The damaged file was kept."
    case .momentSetAside: "The game couldn't go on from where you stopped, so it started from your last save."
    case .notKept: "Your progress isn't being saved. This iPhone may be full."
    }
  }
}
