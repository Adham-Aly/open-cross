// swift-tools-version: 6.3
import Foundation
import PackageDescription

let environment = ProcessInfo.processInfo.environment
let rustLib = environment["OC_RUST_LIB_DIR"] ?? "../.build/shared/debug"

// The oldest macOS the app runs on, and the SDK it is made with, both from tools/env.sh. Swift would write the oldest macOS
// into the program as its SDK too, and newer ones would then show it with the looks of that old one.
let minimum = environment["MACOSX_DEPLOYMENT_TARGET"] ?? "26.6"
let sdk = environment["OC_MACOS_SDK"] ?? "27.2"
let versions = ["-platform_version", "macos", minimum, sdk].flatMap { ["-Xlinker", $0] }

// The generated file is written for Swift 5 and may warn. Everything of ours is Swift 6 and may not.
let ours: [SwiftSetting] = [.swiftLanguageMode(.v6), .treatAllWarnings(as: .error)]

let package = Package(
    name: "OpenCross",
    platforms: [.macOS(minimum)],
    products: [.executable(name: "OpenCross", targets: ["OpenCross"])],
    targets: [
        // Sparkle, which installs updates. As its makers offer it to this tool, without their whole repository.
        .binaryTarget(
            name: "Sparkle", url: "https://github.com/sparkle-project/Sparkle/releases/download/2.11.1/Sparkle-for-Swift-Package-Manager.zip",
            checksum: "a2117a9371eae8058cee212525e16c0613b553ab068e66e70642e3b0a3ef9628"),
        .target(name: "opencrossFFI"),
        .target(
            name: "CoreBindings",
            dependencies: ["opencrossFFI"],
            swiftSettings: [.swiftLanguageMode(.v5)],
            linkerSettings: [.unsafeFlags(["-L\(rustLib)"]), .linkedLibrary("opencross_ffi")]
        ),
        .target(name: "OpenCrossKit", dependencies: ["CoreBindings", "Sparkle"], swiftSettings: ours),
        .executableTarget(
            name: "OpenCross", dependencies: ["OpenCrossKit"], swiftSettings: ours, linkerSettings: [.unsafeFlags(versions)]),
        // The header of oc-ffi-testing, which the tests' library adds to the core. Never part of the app.
        .target(name: "CoreTesting", path: "Tests/CoreTesting"),
        .testTarget(
            name: "OpenCrossKitTests", dependencies: ["OpenCrossKit", "CoreBindings", "CoreTesting"], swiftSettings: ours),
    ]
)
