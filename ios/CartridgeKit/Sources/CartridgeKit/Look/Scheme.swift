import Foundation

/// A project's colours, worked out by `src/ui/schemes.ts` and written by `scripts/shared-fixtures.mjs`.
public struct Scheme: Decodable, Equatable, Identifiable, Sendable {
  public static let all: [Scheme] = {
    guard let file = Bundle.module.url(forResource: "schemes", withExtension: "json"),
      let schemes = try? JSONDecoder().decode([Scheme].self, from: Data(contentsOf: file))
    else { fatalError("the app was built without its colours") }
    return schemes
  }()

  public let id, name: String
  /// Linear sRGB, 0 to 1.
  public let film, body, deep, metal: SIMD3<Float>
  public let ridges: [SIMD3<Float>]
}
