// The `duck` scheme of a web view that shows a network's page, in the artifact sheet and in a piece alike: each request
// of such a page is the host's read of its address (`crates/phone/src/os/ios/artifact.rs`), and what it asks for, a file
// it frames among it, gets the framed policy (`crates/artifact-fence`). A page of the web is refused unread.
import Foundation
import WebKit

final class Pages: NSObject, WKURLSchemeHandler {
  private static var reading: [UInt64: WKURLSchemeTask] = [:]
  private static var requests: UInt64 = 0

  func webView(_ webView: WKWebView, start task: WKURLSchemeTask) { Pages.read(task) }

  func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {
    Pages.reading = Pages.reading.filter { $0.value !== task }
  }

  static func read(_ task: WKURLSchemeTask) {
    guard let url = task.request.url, task.request.mainDocumentURL?.scheme == "duck" else {
      task.didFailWithError(URLError(.noPermissionsToReadFile))
      return
    }
    requests += 1
    let request = requests
    reading[request] = task
    url.absoluteString.withCString { ducktape_phone_artifact_read(request, $0) }
  }

  static func served(_ request: UInt64, status: Int, mime: String, body: Data) {
    guard let task = reading.removeValue(forKey: request), let url = task.request.url else { return }
    let framed: UInt8 = task.request.mainDocumentURL == url ? 0 : 1
    let headers = [
      "Content-Type": mime,
      "Cache-Control": "no-store",
      "Content-Security-Policy": String(cString: ducktape_phone_artifact_policy(framed)),
      "Access-Control-Allow-Origin": "*",
    ]
    guard let response = HTTPURLResponse(url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)
    else {
      task.didFailWithError(URLError(.cannotParseResponse))
      return
    }
    task.didReceive(response)
    task.didReceive(body)
    task.didFinish()
  }
}
