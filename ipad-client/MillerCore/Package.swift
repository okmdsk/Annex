// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "MillerCore",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        .library(
            name: "MillerCore",
            targets: ["MillerCore"]
        ),
    ],
    targets: [
        .target(
            name: "MillerCore"
        ),
        .testTarget(
            name: "MillerCoreTests",
            dependencies: ["MillerCore"]
        ),
    ]
)
