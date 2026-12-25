#if DEBUG
  import GameController
  import SwiftUI

  /// What still runs without a game, for the tests.
  struct RunningLinks: View {
    let player: Player

    var body: some View {
      if CommandLine.arguments.contains("-pretend-controller") {
        TimelineView(.periodic(from: .now, by: 0.2)) { _ in Text("links=\(player.links)") }
      }
    }
  }

  /// A controller for the tests, who can't plug one in: it holds Right, and it can leave.
  struct PretendController: View {
    let player: Player
    @State private var controller: GCVirtualController?
    @State private var leavesWhenAway = false
    @State private var comesBack = false
    @Environment(\.scenePhase) private var phase

    var body: some View {
      if CommandLine.arguments.contains("-pretend-controller") {
        HStack {
          Button("Attach") {
            let configuration = GCVirtualController.Configuration()
            configuration.elements = [GCInputDirectionPad]
            configuration.isHidden = true
            controller = GCVirtualController(configuration: configuration)
            controller?.connect()
          }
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
      } else if CommandLine.arguments.contains("-grab-as-it-lands") {
        Color.clear.allowsHitTesting(false).task { await grabAsItLands() }
      }
    }

    /// No test is quick enough to take hold of the cartridge on its way in.
    private func grabAsItLands() async {
      while !player.cartridge.isOut { try? await Task.sleep(for: .milliseconds(5)) }
      player.cartridge.pressIn()
      player.cartridge.grab(at: 0, points: 10)
      while !player.isAsking { try? await Task.sleep(for: .milliseconds(5)) }
      player.cartridge.pull(to: -100)
      player.cartridge.letGo()
    }
  }
#endif
