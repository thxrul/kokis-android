// swift-tools-version:5.9
import PackageDescription

let package = Package(
  name: "tauri-plugin-kokis-auth",
  platforms: [
    .iOS(.v15)
  ],
  products: [
    .library(
      name: "tauri-plugin-kokis-auth",
      type: .static,
      targets: ["tauri-plugin-kokis-auth"]
    )
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "tauri-plugin-kokis-auth",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources/KokisAuthPlugin",
      linkerSettings: [
        .linkedFramework("UIKit"),
        .linkedFramework("WebKit"),
        .linkedFramework("Security"),
        .linkedFramework("UniformTypeIdentifiers")
      ]
    ),
    .testTarget(
      name: "KokisAuthTests",
      dependencies: ["tauri-plugin-kokis-auth"],
      path: "Tests/KokisAuthTests"
    )
  ]
)
