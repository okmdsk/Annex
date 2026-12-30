// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "AnnexCore",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        .library(
            name: "AnnexCore",
            targets: ["AnnexCore"]
        ),
    ],
    targets: [
        .target(
            name: "AnnexCore"
        ),
        .testTarget(
            name: "AnnexCoreTests",
            dependencies: ["AnnexCore"]
        ),
    ]
)
