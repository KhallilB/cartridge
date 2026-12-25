@testable import CartridgeKit
import Foundation
import Metal
import Testing

private let device = MTLCreateSystemDefaultDevice()

/// The app compiles the shader when it opens, so a build can't find a mistake in it.
@Suite(.enabled("this machine has no graphics") { device != nil }) struct LookControllerShaderTests {
  @Test func theControllersShaderCompiles() throws {
    let file = try #require(Bundle.module.url(forResource: "Controller.metal", withExtension: "txt"))
    let library = try #require(device).makeLibrary(source: String(contentsOf: file, encoding: .utf8), options: nil)
    #expect(Set(library.functionNames) == ["cover", "controller", "paste"])
  }
}
