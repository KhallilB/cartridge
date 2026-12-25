#if DEBUG
  import GameController
  import SwiftUI

  /// A controller for the tests, who can't plug one in: it holds Right, and it can leave.
  struct PretendController: View {
    @State private var controller: GCVirtualController?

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
        }
        .buttonStyle(.bordered)
        .frame(maxHeight: .infinity, alignment: .top)
      }
    }
  }
#endif
