/// What VoiceOver could tell about the game at one moment. It says what is new since the moment before.
public struct Sayings: Equatable, Sendable {
  public var pause: PauseReason?
  /// A controller is in use.
  public var isAttached = false
  /// The messages on the screen now.
  public var messages: [String] = []
  /// Those that are there too, out of sight.
  public var hidden: [String] = []
  /// Said before, and still there.
  private var heard: Set<String> = []

  public init() {}

  /// In one piece, as each announcement would cut off the one before it.
  public mutating func news(since old: Sayings) -> String? {
    var news: [String] = []
    let isNew = pause != old.pause && (old.pause == nil || old.pause == .leftApp || pause == .out)
    switch pause {
    case .out where isNew: news.append("Paused. Press the cartridge in.")
    case .controllerLeft where isNew: news.append("Paused. Your controller disconnected.")
    case .person where isNew, .tray where isNew: news.append("Paused.")
    default: break
    }
    if isAttached != old.isAttached, isAttached || !(isNew && pause == .controllerLeft) {
      news.append(isAttached ? "Controller connected." : "Your controller disconnected.")
    }
    news += messages.filter { !old.heard.contains($0) }
    heard = old.heard.union(messages).intersection(messages + hidden)
    return news.isEmpty ? nil : news.joined(separator: " ")
  }
}
