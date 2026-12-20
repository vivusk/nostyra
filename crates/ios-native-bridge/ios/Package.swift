// swift-tools-version:5.7
import PackageDescription

let package = Package(
    name: "ios-native-bridge",
    platforms: [.iOS(.v16), .macOS(.v12)],
    products: [
        .library(name: "ios-native-bridge", type: .static, targets: ["NostyraPlugin"]),
        .library(name: "NostyraGameLogic", targets: ["NostyraGameLogic"]),
    ],
    dependencies: [.package(name: "Tauri", path: "../.tauri/tauri-api")],
    targets: [
        .target(name: "NostyraFFI"),
        .target(name: "NostyraGameLogic"),
        .target(
            name: "NostyraPlugin",
            dependencies: [
                .product(name: "Tauri", package: "Tauri", condition: .when(platforms: [.iOS])),
                "NostyraFFI",
                "NostyraGameLogic",
            ],
            exclude: ["Game/GameShaders.metal"]
        ),
        .testTarget(name: "NostyraPluginHostTests", dependencies: ["NostyraPlugin"]),
        .testTarget(
            name: "NostyraGameLogicTests",
            dependencies: ["NostyraGameLogic"]
        ),
    ]
)
