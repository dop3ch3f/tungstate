// swift-tools-version:5.9

import PackageDescription

let package = Package(
    name: "tauri-plugin-purchases",
    platforms: [
        .macOS(.v10_15),
        .iOS(.v16),
    ],
    products: [
        .library(
            name: "tauri-plugin-purchases",
            type: .static,
            targets: ["tauri-plugin-purchases"]),
    ],
    dependencies: [
        .package(name: "Tauri", path: "../.tauri/tauri-api"),
        .package(url: "https://github.com/RevenueCat/purchases-ios-spm.git", .upToNextMajor(from: "5.105.0")),
    ],
    targets: [
        .target(
            name: "tauri-plugin-purchases",
            dependencies: [
                .byName(name: "Tauri"),
                .product(name: "RevenueCat", package: "purchases-ios-spm"),
            ],
            path: "Sources")
    ]
)
