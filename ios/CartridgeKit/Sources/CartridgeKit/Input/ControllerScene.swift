import Foundation

/// The controller as the renderer draws it. One unit is about 150 points, y points up,
/// and 0, 0 is the middle of the picture on the table.
public struct ControllerScene: Equatable, Sendable {
  public struct Key: Equatable, Sendable {
    /// Empty for the round key.
    public let key: KeySet
    public let centre, half: SIMD2<Float>
    public let angle, corner: Float
  }

  /// From its key a trace goes across to `lane`, along it to `run`, across to `pin`, and up into the dock.
  /// Traces may cross under the body. Between the body and the dock they never do.
  public struct Trace: Equatable, Sendable {
    public let lane, run, pin: Float
  }

  /// The ten keys in the order of their bits, then the round key.
  public let keys: [Key]
  /// One for each of the ten keys.
  public let traces: [Trace]
  public let bodyCentre, bodyHalf, dock: SIMD2<Float>
  public let bodyCorner: Float
  /// Half the picture's width.
  public let halfWidth: Float
  /// How far the body's top is level, each way from its middle, before it falls at 10°.
  public let shoulder: Float

  /// How far light runs from the key furthest from the cartridge.
  public var longestTrace: Float {
    zip(keys, traces).map { key, trace in
      abs(trace.lane - key.centre.x) + abs(trace.run - key.centre.y) + abs(trace.pin - trace.lane)
        + abs(dock.y - trace.run)
    }.max() ?? 0
  }

  /// The desktop's tilt, from further away, so a key and its touch area line up.
  public static let tilt: Float = 0.4
  public static let eye: Float = 20
  /// The height of a key's top in the shader.
  public static let keyTop: Float = 0.26

  /// Where a point on the tops of the keys shows.
  public func onScreen(_ point: SIMD2<Float>, in frame: CGRect) -> CGPoint {
    let (sine, cosine) = (sin(Self.tilt), cos(Self.tilt))
    let away = Self.eye + point.y * sine - Self.keyTop * cosine
    let scale = Self.eye / away * Float(frame.width) / (2 * halfWidth)
    let up = point.y * cosine + Self.keyTop * sine
    return CGPoint(x: frame.midX + CGFloat(point.x * scale), y: frame.midY - CGFloat(up * scale))
  }

  /// The other way round: the point on the keys' tops that shows at `place`.
  static func onKeys(_ place: CGPoint, in frame: CGRect, halfWidth: Float) -> SIMD2<Float> {
    let unit = CGFloat(2 * halfWidth) / frame.width
    let (across, up) = (Float((place.x - frame.midX) * unit), Float((frame.midY - place.y) * unit))
    let (sine, cosine) = (sin(tilt), cos(tilt))
    let y = (up * (eye - keyTop * cosine) - eye * keyTop * sine) / (eye * cosine - up * sine)
    return SIMD2(across * (eye + y * sine - keyTop * cosine) / eye, y)
  }
}
