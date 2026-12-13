// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "HailKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [
        .library(name: "HailModel", targets: ["HailModel"]),
        .library(name: "HailCallFlow", targets: ["HailCallFlow"]),
    ],
    targets: [
        .target(name: "HailModel"),
        .target(
            name: "HailCallFlow",
            dependencies: ["HailModel"]
        ),
        .testTarget(
            name: "HailModelTests",
            dependencies: ["HailModel"]
        ),
        .testTarget(
            name: "HailCallFlowTests",
            dependencies: ["HailCallFlow", "HailModel"]
        ),
    ]
)
