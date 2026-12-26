#if DEBUG
  import SwiftUI

  /// What the tests can't switch on in a simulator: VoiceOver's double tap and actions, and Increase Contrast.
  struct PretendVoiceOver: View {
    var body: some View {
      if CommandLine.arguments.contains("-pretend-voiceover") {
        Color.clear.allowsHitTesting(false).task {
          while !Task.isCancelled {
            obey()
            try? await Task.sleep(for: .milliseconds(20))
          }
        }
      }
      if CommandLine.arguments.contains("-more-contrast") {
        // The same switch that iOS sets, for this window.
        Color.clear.allowsHitTesting(false).onAppear { Self.window?.traitOverrides.accessibilityContrast = .high }
      }
    }

    private static var window: UIWindow? {
      UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.windows.first }.first
    }

    /// A test writes "Right:Hold", or "Right:" for a double tap, and sees the file go once it is done.
    private func obey() {
      guard let folder = ProcessInfo.processInfo.environment["CARTRIDGE_SAVES"] else { return }
      let place = URL(filePath: folder).appending(path: "voice")
      guard let wish = try? String(contentsOf: place, encoding: .utf8).split(separator: ":") else { return }
      if wish == ["VoiceOver", "Off"] {
        // It is off in a simulator, so only the news of it is missing.
        NotificationCenter.default.post(name: UIAccessibility.voiceOverStatusDidChangeNotification, object: nil)
      } else {
        guard let element = Self.window.flatMap({ Self.element(named: String(wish[0]), in: $0) }) else { return }
        if wish.count == 1 {
          _ = element.accessibilityActivate()
        } else {
          guard let action = element.accessibilityCustomActions?.first(where: { $0.name == wish[1] }) else { return }
          _ = action.actionHandler?(action)
        }
      }
      try? FileManager.default.removeItem(at: place)
    }

    private static func element(named name: String, in view: UIView) -> NSObject? {
      let own = view.accessibilityElements?.lazy.compactMap { $0 as? UIAccessibilityElement }
      return own?.first { $0.accessibilityLabel == name }
        ?? view.subviews.lazy.compactMap { element(named: name, in: $0) }.first
    }
  }
#endif
