// swift-tools-version:5.9
import PackageDescription

let package = Package(
  name: "tauri-plugin-kokis-audio",
  platforms: [
    .iOS(.v15)
  ],
  products: [
    .library(
      name: "tauri-plugin-kokis-audio",
      type: .static,
      targets: ["tauri-plugin-kokis-audio"]
    )
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "tauri-plugin-kokis-audio",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources/KokisAudioPlugin",
      linkerSettings: [
        .linkedFramework("AVFoundation"),
        .linkedFramework("MediaPlayer"),
        .linkedFramework("MediaToolbox"),
        .linkedFramework("Accelerate")
      ]
    ),
    .testTarget(
      name: "KokisAudioTests",
      dependencies: ["tauri-plugin-kokis-audio"],
      path: "Tests/KokisAudioTests"
    )
  ]
)
