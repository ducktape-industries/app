import AppKit
import SwiftUI

/// UIKit's names the iPhone's widgets are written with, as AppKit has them.
typealias UIImage = NSImage
typealias UIColor = NSColor

extension NSImage {
  convenience init(cgImage: CGImage) { self.init(cgImage: cgImage, size: .zero) }
}

extension Image {
  init(uiImage: NSImage) { self.init(nsImage: uiImage) }
}

extension Color {
  init(uiColor: NSColor) { self.init(nsColor: uiColor) }
}

struct UITraitCollection {
  enum Style { case light, dark }

  let userInterfaceStyle: Style
}

extension NSColor {
  static var systemBackground: NSColor { .windowBackgroundColor }

  convenience init(_ drawn: @escaping (UITraitCollection) -> NSColor) {
    self.init(name: nil) { look in
      drawn(UITraitCollection(userInterfaceStyle: look.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? .dark : .light))
    }
  }
}
