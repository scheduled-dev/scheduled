// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ScheduledCoreBindings",
    platforms: [.macOS(.v15)],
    products: [.library(name: "ScheduledCoreBindings", targets: ["ScheduledCoreBindings"])],
    dependencies: [
        .package(url: "https://github.com/apple/swift-protobuf.git", exact: "1.32.0")
    ],
    targets: [
        .target(name: "ScheduledCoreBindings", dependencies: [
            .product(name: "SwiftProtobuf", package: "swift-protobuf")
        ]),
        .testTarget(name: "ScheduledCoreBindingsTests", dependencies: ["ScheduledCoreBindings"])
    ]
)
