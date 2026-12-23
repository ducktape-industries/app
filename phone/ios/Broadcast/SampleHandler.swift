import CoreImage
import Network
import ReplayKit
import UIKit

/// A huddle's shared screen (`crates/av/src/broadcast.rs`): ReplayKit's pictures of the whole screen, at most ten a
/// second at the screen's size in points, sent to the app on the loopback port it left on the team's named pasteboard
/// (`App.swift` `Broadcast`), after the share's token: each a little-endian width, height and row length, then BGRA rows.
final class SampleHandler: RPBroadcastSampleHandler {
  // the OS runs this beside the app, not in it: the phone's own language
  private static let korean = Locale.preferredLanguages.first?.hasPrefix("ko") ?? false
  private static let unasked =
    korean ? "Ducktape의 허들에서 화면을 공유하세요." : "Share your screen from a huddle in Ducktape."
  private static let stopped =
    korean ? "Ducktape가 화면 공유를 멈췄습니다." : "Ducktape stopped sharing your screen."
  private let queue = DispatchQueue(label: "industries.ducktape.mobile.Broadcast")
  private let context = CIContext(options: [.cacheIntermediates: false])
  private let colors = CGColorSpaceCreateDeviceRGB()
  private let scale = 1 / max(UIScreen.main.scale, 1)
  private var connection: NWConnection?
  private var finished = false
  private var sending = false
  private var sent = Date.distantPast

  override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
    let board = UIPasteboard.Name("industries.ducktape.mobile.broadcast")
    let share = UIPasteboard(name: board, create: false)?.data(forPasteboardType: "industries.ducktape.mobile.broadcast.share")
    UIPasteboard.remove(withName: board)
    let bytes = share.map { [UInt8]($0) } ?? []
    guard bytes.count == 18, let port = NWEndpoint.Port(rawValue: UInt16(bytes[16]) | UInt16(bytes[17]) << 8) else {
      queue.sync { end(SampleHandler.unasked) }
      return
    }
    let connection = NWConnection(host: "127.0.0.1", port: port, using: .tcp)
    connection.stateUpdateHandler = { [weak self] state in
      switch state {
      case .ready: self?.hear(connection)
      case .waiting, .failed: self?.end(SampleHandler.unasked)
      default: break
      }
    }
    queue.sync { self.connection = connection }
    connection.start(queue: queue)
    connection.send(content: Data(bytes[0..<16]), completion: .idempotent)
  }

  override func broadcastFinished() {
    queue.sync {
      finished = true
      connection?.cancel()
      connection = nil
    }
  }

  override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
    guard sampleBufferType == .video, let pixels = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
    queue.sync { send(pixels) }
  }

  private func hear(_ connection: NWConnection) {
    connection.receive(minimumIncompleteLength: 1, maximumLength: 1) { [weak self] _, _, complete, error in
      if complete || error != nil {
        self?.end(SampleHandler.stopped)
      } else {
        self?.hear(connection)
      }
    }
  }

  private func end(_ why: String) {
    guard !finished else { return }
    finished = true
    connection?.cancel()
    connection = nil
    finishBroadcastWithError(
      NSError(domain: "industries.ducktape.mobile.Broadcast", code: 1, userInfo: [NSLocalizedDescriptionKey: why]))
  }

  private func send(_ pixels: CVPixelBuffer) {
    guard let connection, !sending, Date().timeIntervalSince(sent) >= 0.1 else { return }
    let image = CIImage(cvPixelBuffer: pixels).transformed(by: CGAffineTransform(scaleX: scale, y: scale))
    let width = Int(image.extent.width) & ~1
    let height = Int(image.extent.height) & ~1
    guard width > 0, height > 0 else { return }
    let row = width * 4
    var picture = Data(count: 12 + row * height)
    picture.withUnsafeMutableBytes { bytes in
      guard let base = bytes.baseAddress else { return }
      for (at, word) in [width, height, row].enumerated() {
        base.storeBytes(of: UInt32(word).littleEndian, toByteOffset: at * 4, as: UInt32.self)
      }
      let bounds = CGRect(origin: image.extent.origin, size: CGSize(width: width, height: height))
      context.render(image, toBitmap: base + 12, rowBytes: row, bounds: bounds, format: .BGRA8, colorSpace: colors)
    }
    sending = true
    sent = Date()
    connection.send(content: picture, completion: .contentProcessed { [weak self] error in
      self?.sending = false
      if error != nil { self?.end(SampleHandler.stopped) }
    })
  }
}
