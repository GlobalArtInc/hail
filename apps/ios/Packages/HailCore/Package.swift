// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "HailCore",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: [
        .library(name: "HailCoreFFI", targets: ["HailCoreFFI"])
    ],
    targets: [
        .binaryTarget(
            name: "HailCoreFFIBinary",
            path: "Frameworks/HailCoreFFI.xcframework"
        ),
        .target(
            name: "HailCoreFFI",
            dependencies: ["HailCoreFFIBinary"],
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [
                .linkedFramework("CoreFoundation"),
                .linkedFramework("CoreAudio"),
                .linkedFramework("AudioToolbox"),
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("Security"),
                .linkedLibrary("resolv"),
                .linkedLibrary("iconv"),
            ]
        ),
        .testTarget(
            name: "HailCoreTests",
            dependencies: ["HailCoreFFI"]
        ),
    ]
)
