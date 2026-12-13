// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "HailKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [
        .library(name: "HailModel", targets: ["HailModel"])
    ],
    targets: [
        .target(name: "HailModel"),
        .testTarget(
            name: "HailModelTests",
            dependencies: ["HailModel"]
        ),
    ]
)
