// swift-tools-version: 6.2
import PackageDescription

let package = Package(
  name: "CartridgeKit",
  platforms: [.iOS(.v26), .macOS(.v15)],
  products: [.library(name: "CartridgeKit", targets: ["CartridgeKit"])],
  targets: [
    // Made by ios/scripts/build-core.sh.
    .binaryTarget(name: "CartridgeCore", path: "../build/CartridgeCore.xcframework"),
    .target(
      name: "CartridgeKit", dependencies: ["CartridgeCore"],
      resources: [
        .process("Look/schemes.json"), .process("Look/Game.metal.txt"), .process("Look/Controller.metal.txt"),
        .process("Look/Dock.metal.txt"), .process("Look/Cartridge.metal.txt"), .copy("Look/key-marks.png"),
      ]),
    .executableTarget(name: "moment-probe", dependencies: ["CartridgeKit"]),
    .testTarget(name: "CartridgeKitTests", dependencies: ["CartridgeCore", "CartridgeKit"], exclude: ["Approved"]),
  ]
)
