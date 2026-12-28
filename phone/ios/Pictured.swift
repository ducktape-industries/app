import ImageIO

#if canImport(UIKit)
  import UIKit
#else
  import AppKit
#endif

/// The pictures Rust keeps for what this phone shows outside the app (`crates/wake`): files in a folder of the caches of
/// the extension that shows them, which the system empties when it needs the room.
enum Pictured {
  static let folder: URL = {
    let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
    let folder = caches.appendingPathComponent("wake", isDirectory: true)
    try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    return folder
  }()

  static func image(_ name: String, side: Int) -> UIImage? {
    name.isEmpty ? nil : image(at: folder.appendingPathComponent(name), side: side)
  }

  static func image(at file: URL, side: Int) -> UIImage? {
    guard let source = CGImageSourceCreateWithURL(file as CFURL, nil) else { return nil }
    let options: [CFString: Any] = [
      kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true,
      kCGImageSourceThumbnailMaxPixelSize: side,
    ]
    return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary).map { UIImage(cgImage: $0) }
  }
}
