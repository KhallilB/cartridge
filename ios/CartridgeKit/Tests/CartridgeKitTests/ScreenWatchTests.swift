import CartridgeKit
import Testing

@Suite struct PacingWatchTests {
  private func watch(isPlaying: Bool) -> ScreenWatch {
    var watch = ScreenWatch()
    (watch.isInFront, watch.isPlaying) = (true, isPlaying)
    return watch
  }

  /// How many refreshes with nothing new it takes to rest.
  private func refreshesToRest(_ watch: ScreenWatch) -> Int? {
    var watch = watch
    return (0...1000).first { _ in
      defer { watch.refreshed(drew: false) }
      return !watch.isOn
    }
  }

  @Test func itFollowsTheScreenForAsLongAsTheGamePlays() {
    #expect(refreshesToRest(watch(isPlaying: true)) == nil)
  }

  @Test func afterAPauseItRestsOnceTheLastPictureIsUp() throws {
    var watch = watch(isPlaying: true)
    for _ in 0..<500 { watch.refreshed(drew: false) }
    watch.isPlaying = false
    #expect(watch.isOn)
    let refreshes = try #require(refreshesToRest(watch))
    #expect((2...60).contains(refreshes))
    watch.refreshed(drew: false)
    watch.refreshed(drew: true)
    #expect(refreshesToRest(watch) == refreshes, "a new picture starts the wait again")
  }

  @Test func aNewPlaceForThePictureWakesIt() {
    var watch = watch(isPlaying: false)
    for _ in 0..<100 { watch.refreshed(drew: false) }
    #expect(!watch.isOn)
    watch.wake()
    #expect(watch.isOn)
  }

  @Test func nothingWakesItWhileTheAppIsAway() {
    var watch = watch(isPlaying: true)
    watch.isInFront = false
    #expect(!watch.isOn)
    watch.wake()
    #expect(!watch.isOn)
    watch.isPlaying = false
    #expect(!watch.isOn)
    watch.isInFront = true
    #expect(watch.isOn, "back in front, the picture is drawn again")
  }
}
