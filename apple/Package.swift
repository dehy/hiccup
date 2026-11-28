// swift-tools-version:5.9
// SPDX-License-Identifier: AGPL-3.0-or-later

// The Hiccup core for Swift. Build it first: scripts/build-apple.sh

import PackageDescription

let package = Package(
    name: "Hiccup",
    platforms: [.macOS(.v13)],
    products: [.library(name: "Hiccup", targets: ["Hiccup"])],
    targets: [
        .binaryTarget(name: "HiccupFFI", path: "build/HiccupFFI.xcframework"),
        .target(
            name: "Hiccup",
            dependencies: ["HiccupFFI"],
            linkerSettings: [
                // What the Rust core calls: the trust store and the network settings.
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("CoreFoundation"),
            ]
        ),
        .testTarget(name: "HiccupTests", dependencies: ["Hiccup"]),
    ]
)
