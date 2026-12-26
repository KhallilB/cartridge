#if DEBUG
  import GameController
  import SwiftUI

  /// What still runs without a game, for the tests.
  struct RunningLinks: View {
    let player: Player

    var body: some View {
      if CommandLine.arguments.contains("-pretend-controller") {
        TimelineView(.periodic(from: .now, by: 0.2)) { _ in Text("asks=\(player.asks) links=\(player.links)") }
      }
    }
  }

  /// A controller for the tests, who can't plug one in: it holds Right, and it can leave.
  struct PretendController: View {
    let player: Player
    /// The room its buttons take at the top and bottom.
    static var clearance: EdgeInsets {
      CommandLine.arguments.contains("-pretend-controller")
        ? EdgeInsets(top: 120, leading: 0, bottom: 150, trailing: 0) : EdgeInsets()
    }
    @State private var controller: GCVirtualController?
    @State private var leavesWhenAway = false
    @State private var comesBack = false
    @Environment(\.scenePhase) private var phase

    var body: some View {
      // So a test can have Controls close under a finger.
      if CommandLine.arguments.contains("-close-on-a-key") {
        Color.clear.allowsHitTesting(false).task {
          while !player.menu.isOpen || player.heldKeys.isEmpty {
            do { try await Task.sleep(for: .milliseconds(50)) } catch { return }
          }
          player.menu.close()
        }
      }
      // For the looks of it, with none of the buttons below.
      if CommandLine.arguments.contains("-attached") { Color.clear.allowsHitTesting(false).task { attach() } }
      if CommandLine.arguments.contains("-pretend-controller") {
        HStack {
          Button("Attach") { attach() }
          Button("Hold Right") { controller?.setPosition(CGPoint(x: 1, y: 0), forDirectionPadElement: GCInputDirectionPad) }
          Button("Detach") { controller?.disconnect() }
          Button("Detach when away") { leavesWhenAway = true }
          Button("Come back too") { comesBack = true }
          Button("Start again") { player.startAgain() }
        }
        .onChange(of: phase) {
          guard leavesWhenAway, phase == .background else { return }
          controller?.disconnect()
          if comesBack { controller?.connect() }
        }
        .buttonStyle(.bordered)
        .frame(maxHeight: .infinity, alignment: .top)
        .overlay(alignment: .bottom) { presses.buttonStyle(.bordered) }
      }
    }

    /// Buttons by where they sit, each pressed and let go. Beside a controller the bottom of the screen is bare.
    @ViewBuilder private var presses: some View {
      if let controller, player.controllers.active != nil {
        let buttons = [
          ("South", GCInputButtonA), ("East", GCInputButtonB), ("Tray", GCInputLeftTrigger),
          ("West", GCInputButtonX), ("R1", GCInputRightShoulder),
        ]
        let ways = [("Push up", 0, 1), ("Push down", 0, -1), ("Push left", -1, 0), ("Push right", 1, 0)]
        VStack {
          Button("Hold East") { controller.setValue(1, forButtonElement: GCInputButtonB) }
          HStack {
            ForEach(buttons, id: \.0) { name, element in
              Button(name) {
                controller.setValue(1, forButtonElement: element)
                after { controller.setValue(0, forButtonElement: element) }
              }
            }
          }
          HStack {
            ForEach(ways, id: \.0) { name, x, y in
              Button(name) {
                controller.setPosition(CGPoint(x: x, y: y), forDirectionPadElement: GCInputDirectionPad)
                after { controller.setPosition(.zero, forDirectionPadElement: GCInputDirectionPad) }
              }
            }
          }
        }
      }
    }

    private func attach() {
      let configuration = GCVirtualController.Configuration()
      configuration.elements = [
        GCInputDirectionPad, GCInputButtonA, GCInputButtonB, GCInputButtonX, GCInputRightShoulder, GCInputLeftTrigger,
      ]
      configuration.isHidden = true
      controller = GCVirtualController(configuration: configuration)
      controller?.connect()
    }

    private func after(_ work: @escaping @MainActor () -> Void) {
      DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { work() }
    }
  }
#endif
