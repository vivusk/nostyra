// swift-tools-version:5.7
import PackageDescription

let package = Package(
    name: "ios-native-bridge",
    platforms: [.iOS(.v16)],
    products: [.library(name: "ios-native-bridge", type: .static, targets: ["NostyraPlugin"])],
    dependencies: [.package(name: "Tauri", path: "../.tauri/tauri-api")],
    targets: [.target(name: "NostyraFFI"), .target(name: "NostyraPlugin", dependencies: ["Tauri", "NostyraFFI"])]
)
