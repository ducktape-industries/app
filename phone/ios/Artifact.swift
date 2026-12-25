// The artifact sheet: a `duck://` page full screen in WebKit behind the artifact fence. Its reads, zip hold and
// follower are Rust's (`crates/phone/src/os/ios/artifact.rs`); its rules and policy are `crates/artifact-fence`'s.
import UIKit
import WebKit

/// The fence's content rule list, compiled once a launch.
enum Fence {
  private static var compiled: WKContentRuleList?
  private static var waiting: [(Result<WKContentRuleList, Error>) -> Void] = []

  static func rules(_ done: @escaping (Result<WKContentRuleList, Error>) -> Void) {
    if let compiled {
      done(.success(compiled))
      return
    }
    waiting.append(done)
    guard waiting.count == 1 else { return }
    let json = String(cString: ducktape_phone_artifact_rules())
    WKContentRuleListStore.default().compileContentRuleList(
      forIdentifier: "ducktape-artifact-fence", encodedContentRuleList: json
    ) { list, error in
      let result: Result<WKContentRuleList, Error>
      if let list {
        Fence.compiled = list
        result = .success(list)
      } else {
        result = .failure(error ?? URLError(.cannotDecodeContentData))
      }
      let answered = Fence.waiting
      Fence.waiting = []
      for done in answered { done(result) }
    }
  }
}

/// The `duck` scheme of an artifact's web view: each request is the host's read of its address.
final class Pages: NSObject, WKURLSchemeHandler {
  private static var reading: [UInt64: WKURLSchemeTask] = [:]
  private static var requests: UInt64 = 0

  func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
    guard let url = task.request.url else {
      task.didFailWithError(URLError(.badURL))
      return
    }
    Pages.requests += 1
    let request = Pages.requests
    Pages.reading[request] = task
    url.absoluteString.withCString { ducktape_phone_artifact_read(request, $0) }
  }

  func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {
    Pages.reading = Pages.reading.filter { $0.value !== task }
  }

  static func served(_ request: UInt64, status: Int, mime: String, body: Data) {
    guard let task = reading.removeValue(forKey: request), let url = task.request.url else { return }
    let headers = [
      "Content-Type": mime,
      "Cache-Control": "no-store",
      "Content-Security-Policy": String(cString: ducktape_phone_artifact_policy()),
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

/// The isolated world's word that the person tapped a link, with its address.
private final class Taps: NSObject, WKScriptMessageHandler {
  weak var sheet: Artifact?

  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    guard let address = message.body as? String, let url = URL(string: address) else { return }
    sheet?.tapped(url)
  }
}

/// A button pressed in 44, however low it is drawn.
private final class Back: UIButton {
  override func point(inside point: CGPoint, with event: UIEvent?) -> Bool {
    bounds.insetBy(dx: min(0, (bounds.width - 44) / 2), dy: min(0, (bounds.height - 44) / 2)).contains(point)
  }
}

/// One artifact page full screen over the app, until Back or Escape.
final class Artifact: UIViewController, WKNavigationDelegate, WKUIDelegate {
  private static var shown: Artifact?
  private static let world = WKContentWorld.world(name: "ducktape-artifact")
  static let peerless = """
    for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCIceCandidate",
      "RTCSessionDescription"]) { delete globalThis[name]; }
    """
  private static let tapsOut = """
    addEventListener("click", (event) => {
      const target = event.target instanceof Element ? event.target : null;
      const link = event.isTrusted && !event.defaultPrevented && target ? target.closest("a[href], area[href]") : null;
      if (!link || typeof link.href !== "string") return;
      const bare = (address) => address.split("#")[0];
      if (link.hash && bare(link.href) === bare(location.href)) return;
      event.preventDefault();
      webkit.messageHandlers.tap.postMessage(link.href);
    });
    """

  private let ticket: UInt64
  private let address: URL
  private let pages = Pages()
  private let taps = Taps()
  private let back = Back(type: .system)
  private let loading = UIActivityIndicatorView(style: .large)
  private let failure = UILabel()
  private var web: WKWebView?
  private var finished = false
  private var revived = false

  private init(ticket: UInt64, address: URL) {
    self.ticket = ticket
    self.address = address
    super.init(nibName: nil, bundle: nil)
    modalPresentationStyle = .fullScreen
    taps.sheet = self
  }

  required init?(coder: NSCoder) { return nil }

  static func show(ticket: UInt64, address: String) {
    guard let shown else {
      present(ticket: ticket, address: address)
      return
    }
    shown.close { Artifact.present(ticket: ticket, address: address) }
  }

  private static func present(ticket: UInt64, address: String) {
    guard let url = URL(string: address), let top = Files.top() else {
      ducktape_phone_artifact_closed(ticket)
      return
    }
    let sheet = Artifact(ticket: ticket, address: url)
    shown = sheet
    top.present(sheet, animated: true)
  }

  static func changed(_ ticket: UInt64) {
    guard let shown, shown.ticket == ticket else { return }
    shown.web?.reload()
  }

  private static func serves(_ url: URL?) -> Bool {
    (url?.absoluteString ?? "").withCString { ducktape_phone_artifact_serves($0) } != 0
  }

  override func viewDidLoad() {
    super.viewDidLoad()
    view.backgroundColor = .systemBackground
    back.setTitle(Spoken.says("Back", "뒤로"), for: .normal)
    back.setImage(UIImage(systemName: "chevron.backward"), for: .normal)
    back.addAction(UIAction { [weak self] _ in self?.close {} }, for: .touchUpInside)
    back.titleLabel?.font = .preferredFont(forTextStyle: .subheadline)
    back.titleLabel?.adjustsFontForContentSizeCategory = true
    failure.font = .preferredFont(forTextStyle: .body)
    failure.adjustsFontForContentSizeCategory = true
    failure.numberOfLines = 0
    failure.textAlignment = .center
    failure.isHidden = true
    for part in [back, loading, failure] as [UIView] {
      part.translatesAutoresizingMaskIntoConstraints = false
      view.addSubview(part)
    }
    let safe = view.safeAreaLayoutGuide
    let readable = view.readableContentGuide
    NSLayoutConstraint.activate([
      back.topAnchor.constraint(equalTo: safe.topAnchor),
      back.leadingAnchor.constraint(equalTo: readable.leadingAnchor),
      loading.centerXAnchor.constraint(equalTo: view.centerXAnchor),
      loading.centerYAnchor.constraint(equalTo: view.centerYAnchor),
      failure.centerYAnchor.constraint(equalTo: view.centerYAnchor),
      failure.leadingAnchor.constraint(equalTo: readable.leadingAnchor),
      failure.trailingAnchor.constraint(equalTo: readable.trailingAnchor),
    ])
    loading.startAnimating()
    Fence.rules { [weak self] result in
      switch result {
      case .success(let rules): self?.open(rules)
      case .failure(let error): self?.failed(
          Spoken.says("This page's fence did not compile: ", "이 페이지의 보호 규칙을 준비하지 못했습니다: ")
            + error.localizedDescription)
      }
    }
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    becomeFirstResponder()
  }

  override var canBecomeFirstResponder: Bool { true }

  override var keyCommands: [UIKeyCommand]? {
    [UIKeyCommand(input: UIKeyCommand.inputEscape, modifierFlags: [], action: #selector(escape))]
  }

  @objc private func escape() { close {} }

  /// VoiceOver's own Back, two fingers drawn in a Z.
  override func accessibilityPerformEscape() -> Bool {
    close {}
    return true
  }

  private func open(_ rules: WKContentRuleList) {
    let config = WKWebViewConfiguration()
    config.websiteDataStore = .nonPersistent()
    config.setURLSchemeHandler(pages, forURLScheme: "duck")
    config.preferences.javaScriptCanOpenWindowsAutomatically = false
    let content = config.userContentController
    content.add(rules)
    content.addUserScript(
      WKUserScript(source: Artifact.peerless, injectionTime: .atDocumentStart, forMainFrameOnly: false))
    content.addUserScript(
      WKUserScript(
        source: Artifact.tapsOut, injectionTime: .atDocumentStart, forMainFrameOnly: false, in: Artifact.world))
    content.add(taps, contentWorld: Artifact.world, name: "tap")
    let web = WKWebView(frame: .zero, configuration: config)
    web.navigationDelegate = self
    web.uiDelegate = self
    web.translatesAutoresizingMaskIntoConstraints = false
    view.insertSubview(web, at: 0)
    NSLayoutConstraint.activate([
      web.topAnchor.constraint(equalTo: back.bottomAnchor),
      web.leadingAnchor.constraint(equalTo: view.leadingAnchor),
      web.trailingAnchor.constraint(equalTo: view.trailingAnchor),
      web.bottomAnchor.constraint(equalTo: view.bottomAnchor),
    ])
    self.web = web
    web.load(URLRequest(url: address))
  }

  fileprivate func tapped(_ url: URL) {
    guard Artifact.serves(url) else {
      close { url.absoluteString.withCString { ducktape_phone_artifact_link($0) } }
      return
    }
    web?.load(URLRequest(url: url))
  }

  private func close(then next: @escaping () -> Void) {
    guard Artifact.shown === self else { return }
    Artifact.shown = nil
    web?.configuration.userContentController.removeAllScriptMessageHandlers()
    web?.stopLoading()
    ducktape_phone_artifact_closed(ticket)
    dismiss(animated: true, completion: next)
  }

  private func failed(_ said: String) {
    loading.stopAnimating()
    failure.text = said
    failure.isHidden = false
    UIAccessibility.post(notification: .layoutChanged, argument: failure)
  }

  private func failedToLoad(_ error: Error) {
    guard loading.isAnimating else { return }
    failed(error.localizedDescription)
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    let inMainFrame = action.targetFrame?.isMainFrame ?? true
    guard inMainFrame else {
      decisionHandler(.allow)
      return
    }
    decisionHandler(Artifact.serves(action.request.url) ? .allow : .cancel)
  }

  func webView(
    _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? { nil }

  func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
    loading.stopAnimating()
    failure.isHidden = true
    finished = false
    (webView.url?.absoluteString ?? "").withCString { ducktape_phone_artifact_at(ticket, $0) }
  }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    failedToLoad(error)
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    failedToLoad(error)
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    finished = true
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    guard finished, !revived else {
      failed(
        Spoken.says(
          "iOS stopped this page, most likely because it needed more memory than the phone allows.",
          "iOS가 이 페이지를 멈췄습니다. 휴대폰이 허용하는 것보다 메모리가 더 필요했을 가능성이 큽니다."))
      return
    }
    revived = true
    webView.reload()
  }
}

@_cdecl("ducktape_phone_artifact_show")
public func ducktapePhoneArtifactShow(_ ticket: UInt64, _ address: UnsafePointer<CChar>) {
  let address = String(cString: address)
  DispatchQueue.main.async { Artifact.show(ticket: ticket, address: address) }
}

@_cdecl("ducktape_phone_artifact_changed")
public func ducktapePhoneArtifactChanged(_ ticket: UInt64) {
  DispatchQueue.main.async { Artifact.changed(ticket) }
}

@_cdecl("ducktape_phone_artifact_served")
public func ducktapePhoneArtifactServed(
  _ request: UInt64, _ status: UInt16, _ mime: UnsafePointer<CChar>, _ body: UnsafePointer<UInt8>?, _ length: Int
) {
  let mime = String(cString: mime)
  let data = body.map { Data(bytes: $0, count: length) } ?? Data()
  DispatchQueue.main.async { Pages.served(request, status: Int(status), mime: mime, body: data) }
}
