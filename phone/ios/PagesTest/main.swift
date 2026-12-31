// `make -C phone ios-pages-test`: what WebKit is answered for a network's page and for what that page asks for
// (`Pages.swift`), on requests this file plays. A file that a page frames is fenced off from it, or it uses the camera
// and the microphone the person let the page have. A page of the web, or nobody named, is answered nothing.
import Foundation
import WebKit

func expect(_ holds: Bool, _ what: String) {
  if holds { return }
  FileHandle.standardError.write(Data("not so: \(what)\n".utf8))
  exit(1)
}

final class Asked: NSObject, WKURLSchemeTask {
  let request: URLRequest
  var header: [String: String] = [:]
  var body = Data()
  var finished = false
  var refused = false

  init(_ address: String, by page: String?) {
    var request = URLRequest(url: URL(string: address)!)
    request.mainDocumentURL = page.flatMap(URL.init(string:))
    self.request = request
  }

  func didReceive(_ response: URLResponse) {
    header = (response as? HTTPURLResponse)?.allHeaderFields as? [String: String] ?? [:]
  }
  func didReceive(_ data: Data) { body.append(data) }
  func didFinish() { finished = true }
  func didFailWithError(_ error: Error) { refused = true }
}

var read: [String] = []
let policies = ["the page's own", "one framed in it"].map { (policy: String) in strdup(policy)! }

func ducktape_phone_artifact_policy(_ framed: UInt8) -> UnsafePointer<CChar> { UnsafePointer(policies[Int(framed)]) }

func ducktape_phone_artifact_read(_ request: UInt64, _ address: UnsafePointer<CChar>) {
  read.append(String(cString: address))
  Pages.served(request, status: 200, mime: "text/html", body: Data(String(cString: address).utf8))
}

func answered(_ address: String, by page: String) -> Asked {
  let asked = Asked(address, by: page)
  Pages.read(asked)
  expect(asked.finished && !asked.refused, "\(address) is answered")
  expect(asked.body == Data(address.utf8), "\(address) is answered with its own read")
  return asked
}

let page = "duck://pond-1a2b3c4d/@fay/files/shared/plan.html"
for address in [page, page + "?v=2", page + "#costs"] {
  let asked = answered(address, by: address)
  expect(asked.header["Content-Security-Policy"] == "the page's own", "\(address) is the page itself")
}
for file in ["other.html", "plan.js"] {
  let asked = answered("duck://pond-1a2b3c4d/@fay/files/shared/\(file)", by: page)
  expect(asked.header["Content-Security-Policy"] == "one framed in it", "\(file) is fenced off from the page around it")
  expect(asked.header["Access-Control-Allow-Origin"] == "*", "a file fenced off still loads what it asks for")
}
read = []
for other in ["https://site.example/", "http://127.0.0.1:8080/", "data:text/html,a", nil] {
  let asked = Asked(page, by: other)
  Pages.read(asked)
  expect(asked.refused && !asked.finished && asked.body.isEmpty, "\(other ?? "nobody") is answered nothing")
  expect(read.isEmpty, "nothing is read for \(other ?? "nobody")")
}
print("pages: ok")
