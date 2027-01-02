// Asks the person, by the page's own address, when a page of a network wants the camera or the microphone, and ends the
// yes with the page. WebKit would name the app and keep the yes for every file of the network (phone/README.md, The
// artifact sheet).
import UIKit
import WebKit

/// What the pages of one web view wish to use.
final class PageAsks {
  typealias TakesTheQuestionOff = () -> Void
  typealias PutsToThePerson = (
    _ page: String, _ uses: WKMediaCaptureType, _ answer: @escaping (Bool) -> Void
  ) -> TakesTheQuestionOff

  /// One that WebKit waits on, which hears the first answer alone.
  private final class Question {
    private var unheard: ((WKPermissionDecision) -> Void)?
    var takeOff: TakesTheQuestionOff = {}

    init(_ decide: @escaping (WKPermissionDecision) -> Void) { unheard = decide }

    func answer(_ decision: WKPermissionDecision) {
      let decide = unheard
      unheard = nil
      decide?(decision)
    }
  }

  private let puts: PutsToThePerson
  private var addressTheNetworksPageWasLoadedFrom: String?
  private var question: Question?

  init(puts: @escaping PutsToThePerson = PageAsks.alert) { self.puts = puts }

  deinit { withdrawTheQuestion() }

  func committed(_ web: WKWebView) {
    committed(web.url, forgetEveryYes: web.forgetEveryYes)
  }

  func committed(_ address: URL?, forgetEveryYes: () -> Void) {
    withdrawTheQuestion()
    addressTheNetworksPageWasLoadedFrom = address?.scheme == "duck" ? address?.absoluteString : nil
    if addressTheNetworksPageWasLoadedFrom != nil { forgetEveryYes() }
  }

  func asked(_ web: WKWebView, _ uses: WKMediaCaptureType, _ decide: @escaping (WKPermissionDecision) -> Void) {
    asked(uses, isBeforeThePerson: PageAsks.isBeforeThePerson(web), decide)
  }

  func asked(
    _ uses: WKMediaCaptureType, isBeforeThePerson: Bool, _ decide: @escaping (WKPermissionDecision) -> Void
  ) {
    guard let page = addressTheNetworksPageWasLoadedFrom else { return decide(.prompt) }
    guard isBeforeThePerson else { return decide(.deny) }
    withdrawTheQuestion()
    let question = Question(decide)
    self.question = question
    question.takeOff = puts(page, uses) { question.answer($0 ? .grant : .deny) }
  }

  func withdrawTheQuestion() {
    let question = self.question
    self.question = nil
    question?.answer(.deny)
    question?.takeOff()
  }

  private static func isBeforeThePerson(_ web: WKWebView) -> Bool {
    var top = UIWindow.ofTheApp?.rootViewController
    while let shown = top?.presentedViewController, !Files.leaves(shown) { top = shown }
    guard let top else { return false }
    return !web.isHidden && web.isDescendant(of: top.view)
  }

  private struct Words: Decodable {
    let head: String
    let body: String
    let refuse: String
    let allow: String
  }

  private static func words(_ page: String, _ uses: WKMediaCaptureType) -> Words? {
    let (camera, microphone): (UInt8, UInt8) = (uses == .microphone ? 0 : 1, uses == .camera ? 0 : 1)
    guard let said = page.withCString({ ducktape_phone_page_asks($0, camera, microphone) }) else { return nil }
    defer { ducktape_phone_text_free(said) }
    return try? JSONDecoder().decode(Words.self, from: Data(String(cString: said).utf8))
  }

  private static func alert(
    _ page: String, _ uses: WKMediaCaptureType, _ answer: @escaping (Bool) -> Void
  ) -> TakesTheQuestionOff {
    guard let words = words(page, uses) else {
      answer(false)
      return {}
    }
    let alert = UIAlertController(title: words.head, message: words.body, preferredStyle: .alert)
    alert.addAction(UIAlertAction(title: words.refuse, style: .cancel) { _ in answer(false) })
    alert.addAction(UIAlertAction(title: words.allow, style: .default) { _ in answer(true) })
    Files.show(alert) { answer(false) }
    return { [weak alert] in if let alert { Files.takeOff(alert) } }
  }
}

extension WKWebView {
  fileprivate func forgetEveryYes() {
    setCameraCaptureState(.none)
    setMicrophoneCaptureState(.none)
  }
}
