// swift-tools-version:5.9
import PackageDescription

let package = Package(
  name: "tauri-plugin-kokis-platform",
  platforms: [
    .iOS(.v15)
  ],
  products: [
    .library(
      name: "tauri-plugin-kokis-platform",
      type: .static,
      targets: ["tauri-plugin-kokis-platform"]
    )
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "tauri-plugin-kokis-platform",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources/KokisPlatformPlugin",
      linkerSettings: [
        .linkedFramework("UIKit"),
        .linkedFramework("WebKit"),
        .linkedFramework("CarPlay")
      ]
    ),
    .testTarget(
      name: "KokisPlatformTests",
      dependencies: ["tauri-plugin-kokis-platform"],
      path: "Tests/KokisPlatformTests"
    )
  ]
)
