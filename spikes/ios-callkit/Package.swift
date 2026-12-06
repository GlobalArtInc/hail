// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "HailCallKitSpike",
    platforms: [.iOS(.v15)],
    products: [
        .library(name: "HailCallKitSpike", targets: ["HailCallKitSpike"])
    ],
    dependencies: [
        .package(path: "CallFlow")
    ],
    targets: [
        .binaryTarget(name: "HailBaresip", path: "Frameworks/HailBaresip.xcframework"),
        .target(
            name: "HailSpikeEngineC",
            dependencies: ["HailBaresip"],
            linkerSettings: [
                .linkedFramework("AudioToolbox"),
                .linkedFramework("CoreAudio"),
                .linkedFramework("CoreFoundation"),
                .linkedLibrary("resolv"),
            ]
        ),
        .target(
            name: "HailSpikeEngine",
            dependencies: [
                "HailSpikeEngineC",
                .product(name: "CallFlow", package: "CallFlow"),
            ]
        ),
        .target(
            name: "HailCallKitSpike",
            dependencies: [
                "HailSpikeEngine",
                .product(name: "CallFlow", package: "CallFlow"),
            ],
            linkerSettings: [
                .linkedFramework("AVFAudio"),
                .linkedFramework("CallKit"),
            ]
        ),
    ]
)
