// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "SlateLinkApp",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "SlateLinkApp", targets: ["SlateLinkApp"])
    ],
    targets: [
        .systemLibrary(
            name: "CSlateLink",
            path: "Sources/CSlateLink"
        ),
        .executableTarget(
            name: "SlateLinkApp",
            dependencies: ["CSlateLink"],
            path: "Sources/SlateLinkApp",
            swiftSettings: [
                .swiftLanguageMode(.v5)
            ],
            linkerSettings: [
                .unsafeFlags([
                    "-L../target/release",
                    "-lslatelink_core"
                ]),
                .linkedFramework("AppKit"),
                .linkedFramework("SwiftUI"),
                .linkedFramework("CoreImage"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("CoreMedia"),
                .linkedFramework("CoreVideo"),
                .linkedFramework("ImageIO"),
                .linkedFramework("ApplicationServices"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("AudioToolbox"),
                .linkedFramework("CoreAudio"),
                .linkedFramework("VideoToolbox"),
                .linkedFramework("UniformTypeIdentifiers"),
                .linkedFramework("Security"),
                .linkedFramework("Network"),
                .linkedFramework("IOKit"),
                .linkedFramework("ServiceManagement"),
                .linkedLibrary("System")
            ]
        )
    ]
)
