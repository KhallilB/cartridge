/// Stretches the game's sound to the speaker's rate with a smooth curve through four samples.
/// It keeps its place between calls, so blocks join without a click.
public struct Resampler {
  private var lastThree = [Int16](repeating: 0, count: 6)
  /// How far the next output is past the oldest of the last three.
  private var position = 0.0

  public init() {}

  /// `ratio` is how many pairs go in for each that comes out. Returns the pairs written.
  /// `output` needs room for the input divided by `ratio`, and one more. Sound without room is dropped.
  public mutating func process(
    _ input: UnsafeBufferPointer<Int16>, ratio: Double, into output: UnsafeMutableBufferPointer<Int16>
  ) -> Int {
    precondition(ratio > 0)
    let pairs = input.count / 2
    guard pairs > 0 else { return 0 }
    var written = 0
    lastThree.withUnsafeMutableBufferPointer { (before: inout UnsafeMutableBufferPointer<Int16>) -> Void in
      func sample(_ index: Int) -> Int16 {
        if index < 6 { return before[index] }
        return input[index - 6]
      }
      while Int(position) < pairs {
        let first = Int(position) * 2
        let part = Float(position - position.rounded(.down))
        if written * 2 + 1 < output.count {
          for side in 0..<2 {
            let (a, b) = (Float(sample(first + side)), Float(sample(first + side + 2)))
            let (c, d) = (Float(sample(first + side + 4)), Float(sample(first + side + 6)))
            output[written * 2 + side] = Self.curve(a, b, c, d, part)
          }
          written += 1
        }
        position += ratio
      }
      let kept = (0..<6).map { sample(pairs * 2 + $0) }
      for (index, value) in kept.enumerated() { before[index] = value }
    }
    position -= Double(pairs)
    return written
  }

  /// Hermite: passes through `b` and `c`, with the slopes their neighbours give.
  private static func curve(_ a: Float, _ b: Float, _ c: Float, _ d: Float, _ part: Float) -> Int16 {
    let slope = (c - a) / 2
    let bend = a - 2.5 * b + 2 * c - d / 2
    let twist = (d - a) / 2 + 1.5 * (b - c)
    let value = ((twist * part + bend) * part + slope) * part + b
    return Int16(min(max(value.rounded(), -32768), 32767))
  }
}
