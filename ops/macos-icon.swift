// macos-icon.swift <icon.svg> <icon-small.svg> <out.icns>: AppKit rasterizes the icon, its small drawing under
// 48 pixels, and writes it as one .icns file the way iconutil does:
// 16 and 32 pixel 1x sizes as run-length ARGB (ic04, ic05), every other size as PNG.
import AppKit
import Foundation

func drawing(_ path: String) -> NSImage {
    guard let image = NSImage(contentsOf: URL(fileURLWithPath: path)) else {
        fatalError("Cannot decode bundle icon: \(path)")
    }
    return image
}
let large = drawing(CommandLine.arguments[1])
let small = drawing(CommandLine.arguments[2])
let destination = URL(fileURLWithPath: CommandLine.arguments[3])
enum Encoding { case argb, png }
let kinds: [(String, Int, Encoding)] = [("ic04", 16, .argb), ("ic05", 32, .argb),
    ("ic11", 32, .png), ("ic12", 64, .png), ("ic07", 128, .png), ("ic13", 256, .png),
    ("ic08", 256, .png), ("ic14", 512, .png), ("ic09", 512, .png), ("ic10", 1024, .png)]
func bigEndian(_ value: Int) -> Data {
    withUnsafeBytes(of: UInt32(value).bigEndian) { Data($0) }
}
func render(_ pixels: Int) -> NSBitmapImageRep {
    guard let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels,
        pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
        isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: pixels * 4, bitsPerPixel: 32),
        let context = NSGraphicsContext(bitmapImageRep: bitmap) else {
        fatalError("Cannot allocate bundle icon")
    }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = context
    (pixels < 48 ? small : large).draw(in: NSRect(x: 0, y: 0, width: pixels, height: pixels),
        from: .zero, operation: .copy, fraction: 1)
    NSGraphicsContext.restoreGraphicsState()
    return bitmap
}
func runLength(_ bytes: [UInt8]) -> Data {
    var out = Data()
    var start = 0
    while start < bytes.count {
        var run = 1
        while start + run < bytes.count, run < 130, bytes[start + run] == bytes[start] {
            run += 1
        }
        if run >= 3 {
            out.append(contentsOf: [UInt8(0x80 + run - 3), bytes[start]])
            start += run
            continue
        }
        var end = start
        while end < bytes.count, end - start < 128,
            !(end + 2 < bytes.count && bytes[end] == bytes[end + 1] && bytes[end] == bytes[end + 2]) {
            end += 1
        }
        out.append(UInt8(end - start - 1))
        out.append(contentsOf: bytes[start..<end])
        start = end
    }
    return out
}
func argb(_ bitmap: NSBitmapImageRep, _ pixels: Int) -> Data {
    guard let rgba = bitmap.bitmapData else { fatalError("Cannot read bundle icon") }
    var planes = [[UInt8]](repeating: [], count: 4)
    for pixel in 0..<(pixels * pixels) {
        let alpha = Int(rgba[pixel * 4 + 3])
        planes[0].append(UInt8(alpha))
        for channel in 0..<3 {
            let value = Int(rgba[pixel * 4 + channel])
            planes[channel + 1].append(alpha == 0 ? 0 : UInt8(min(255, (value * 255 + alpha / 2) / alpha)))
        }
    }
    return planes.reduce(Data("ARGB".utf8)) { $0 + runLength($1) }
}
var entries = Data()
for (kind, pixels, encoding) in kinds {
    let bitmap = render(pixels)
    let data: Data
    switch encoding {
    case .argb:
        data = argb(bitmap, pixels)
    case .png:
        guard let png = bitmap.representation(using: .png, properties: [:]) else {
            fatalError("Cannot encode bundle icon")
        }
        data = png
    }
    entries.append(Data(kind.utf8))
    entries.append(bigEndian(8 + data.count))
    entries.append(data)
}
var icns = Data("icns".utf8)
icns.append(bigEndian(8 + entries.count))
icns.append(entries)
try icns.write(to: destination)
