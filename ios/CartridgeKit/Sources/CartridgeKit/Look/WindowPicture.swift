import CoreGraphics
import Foundation

/// The picture in the cartridge's window. Two are equal only when they are the same one.
public final class WindowPicture: Equatable, Sendable {
  let width, height: Int
  let pixels: Data

  /// `pixels` holds red, green, blue and one unused byte for each, from the top left. Nil if they don't fill the size.
  public init?(width: Int, height: Int, pixels: Data) {
    guard width > 0, height > 0, pixels.count == width * height * 4 else { return nil }
    (self.width, self.height, self.pixels) = (width, height, pixels)
  }

  /// Metal wants a picture even when none is shown.
  static let blank = WindowPicture(width: 1, height: 1, pixels: Data(count: 4))!

  public static func == (one: WindowPicture, other: WindowPicture) -> Bool { one === other }

  /// For drawing without the graphics chip.
  var image: CGImage? {
    CGDataProvider(data: pixels as CFData).flatMap {
      CGImage(
        width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue), provider: $0, decode: nil,
        shouldInterpolate: true, intent: .defaultIntent)
    }
  }
}
