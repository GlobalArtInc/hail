// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "CallFlow",
    platforms: [.iOS(.v15), .macOS(.v14)],
    products: [
        .library(name: "CallFlow", targets: ["CallFlow"])
    ],
    targets: [
        .target(name: "CallFlow"),
        .testTarget(name: "CallFlowTests", dependencies: ["CallFlow"]),
    ]
)
