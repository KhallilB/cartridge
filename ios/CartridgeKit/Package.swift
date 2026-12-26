// swift-tools-version: 6.2
import PackageDescription

let package = Package(
  name: "CartridgeKit",
  platforms: [.iOS(.v26), .macOS(.v14)],
  products: [.library(name: "CartridgeKit", targets: ["CartridgeCore"])],
  targets: [
    // Made by ios/scripts/build-core.sh.
    .binaryTarget(name: "CartridgeCore", path: "../build/CartridgeCore.xcframework"),
    .testTarget(name: "CartridgeKitTests", dependencies: ["CartridgeCore"]),
  ]
)
