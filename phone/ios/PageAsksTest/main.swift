// `make -C phone ios-asks-test`: whom a yes to the camera or the microphone is for, and when it ends (`PageAsks.swift`).
// WebKit, the person and the screen are played here. What WebKit keeps of a yes is WebKit's own, so this asks only that
// it is told to forget before the next page can ask.
import UIKit
import WebKit

func expect(_ holds: Bool, _ what: String) {
  if holds { return }
  FileHandle.standardError.write(Data("not so: \(what)\n".utf8))
  exit(1)
}

/// The app's own, which put nothing on a screen here.
enum Files {
  static func show(_ controller: UIViewController, gone: @escaping () -> Void) {}
  static func takeOff(_ controller: UIViewController) {}
  static func leaves(_ controller: UIViewController) -> Bool { false }
}
extension UIWindow { static var ofTheApp: UIWindow? { nil } }
func ducktape_phone_page_asks(_: UnsafePointer<CChar>, _: UInt8, _: UInt8) -> UnsafeMutablePointer<CChar>? { nil }
func ducktape_phone_text_free(_: UnsafeMutablePointer<CChar>) {}

/// One web view with the person before it.
final class Played {
  var put: [(page: String, uses: WKMediaCaptureType, answer: (Bool) -> Void)] = []
  var takenOff = 0
  var forgotten = 0
  var decided: [WKPermissionDecision] = []
  var asks: PageAsks?

  init() {
    asks = PageAsks { [unowned self] page, uses, answer in
      self.put.append((page, uses, answer))
      return { self.takenOff += 1 }
    }
  }

  func loads(_ address: String) { asks?.committed(URL(string: address)) { forgotten += 1 } }

  func asks(for uses: WKMediaCaptureType, isBeforeThePerson: Bool = true) {
    asks?.asked(uses, isBeforeThePerson: isBeforeThePerson) { self.decided.append($0) }
  }
}

let plan = "duck://pond-1a2b3c4d/@fay/files/shared/plan.html"
let other = "duck://pond-1a2b3c4d/@fay/files/shared/other.html"

let allowed = Played()
allowed.loads(plan)
allowed.asks(for: .cameraAndMicrophone)
expect(allowed.put.map(\.page) == [plan], "the page is named by the address it was loaded from")
expect(allowed.put.map(\.uses) == [.cameraAndMicrophone], "what it wishes to use is said")
expect(allowed.decided.isEmpty, "WebKit waits for the person")
allowed.put[0].answer(true)
allowed.put[0].answer(false)
expect(allowed.decided == [.grant], "a yes is heard once, whatever iOS says as the question goes")
expect(allowed.forgotten == 1, "what a page before it was allowed is taken back as a page comes")
allowed.loads(other)
expect(allowed.forgotten == 2 && allowed.decided == [.grant], "the next page begins with no yes")
allowed.asks(for: .camera)
allowed.put[1].answer(false)
expect(allowed.put[1].page == other && allowed.decided == [.grant, .deny], "and is asked for by its own address")

let left = Played()
left.loads(plan)
left.asks(for: .camera)
left.loads(other)
expect(left.decided == [.deny] && left.takenOff == 1, "a question goes with its page")
left.put[0].answer(true)
left.asks(for: .microphone)
left.put[0].answer(true)
expect(left.decided == [.deny], "a press on a question that is gone allows nobody anything")
left.put[1].answer(true)
expect(left.decided == [.deny, .grant], "the page that came is answered by its own")

let hidden = Played()
hidden.loads(plan)
hidden.asks(for: .camera, isBeforeThePerson: false)
expect(hidden.put.isEmpty && hidden.decided == [.deny], "a page nobody sees is refused unasked")
hidden.asks(for: .camera)
hidden.asks?.withdrawTheQuestion()
hidden.put[0].answer(true)
expect(hidden.decided == [.deny, .deny] && hidden.takenOff == 1, "a page that goes out of sight takes its question along")

let closed = Played()
closed.loads(plan)
closed.asks(for: .microphone)
closed.asks = nil
expect(closed.decided == [.deny] && closed.takenOff == 1, "WebKit is answered as the web view goes")

let site = Played()
for address in ["https://meet.example/room", "http://127.0.0.1:8080/", "data:text/html,a"] {
  site.loads(address)
  site.asks(for: .camera)
}
expect(site.put.isEmpty && site.decided == [.prompt, .prompt, .prompt], "WebKit asks for a page of the web itself")
expect(site.forgotten == 0, "and keeps what a site was allowed")
site.loads(plan)
site.asks(for: .camera)
expect(site.put.map(\.page) == [plan] && site.forgotten == 1, "a network's page in the same web view is the app's to ask for")
print("asks: ok")
