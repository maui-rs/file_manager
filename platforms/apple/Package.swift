// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Mauifile_manager",
    platforms: [.iOS(.v15), .macOS(.v12), .tvOS(.v15), .watchOS("26.0")],
    products: [.library(name: "Mauifile_manager", type: .static, targets: ["Mauifile_manager"])],
    targets: [.target(name: "Mauifile_manager", path: "Sources")]
)
