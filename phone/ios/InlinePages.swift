// The web pieces' pages: a WKWebView per page over the app's own view, where its piece paints. Rust makes,
// places and steers each (`crates/phone/src/os/ios/pages.rs`) and says which addresses load (`ducktape_pages_loads`).
import UIKit
import WebKit

final class InlinePages: NSObject, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
  static let shared = InlinePages()
  private var views: [UInt64: InlineWeb] = [:]
  private var serves: [UInt64: [String]] = [:]
  private var owned: [UInt64: String] = [:]
  private var numbered: [String: UInt32] = [:]
  private var bridged: [UInt32: (page: UInt64, token: String, id: Int)] = [:]
  private var lastSocket: UInt32 = 0
  private var watching: [UInt64: [NSKeyValueObservation]] = [:]
  private var statuses: [UInt64: Int32] = [:]
  private var out: Set<UInt64> = []
  private var fencing: [UInt64: URL] = [:]
  private let duck = Pages()
  private var dark = false
  private var zoom = 1.0
  private var clear: [CGRect] = []

  private static func host() -> UIView? {
    let windows = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.keyWindow }
    return windows.first?.rootViewController?.view
  }

  private static func loads(_ url: URL?) -> Bool {
    (url?.absoluteString ?? "").withCString { ducktape_pages_loads($0) } != 0
  }

  func open(_ page: UInt64, _ address: String) {
    guard views[page] == nil, let url = URL(string: address), let host = InlinePages.host() else { return }
    let fenced = url.scheme == "duck"
    let config = WKWebViewConfiguration()
    config.preferences.javaScriptCanOpenWindowsAutomatically = false
    let content = config.userContentController
    if fenced {
      config.websiteDataStore = .nonPersistent()
      config.setURLSchemeHandler(duck, forURLScheme: "duck")
      content.addUserScript(
        WKUserScript(source: Artifact.peerless, injectionTime: .atDocumentStart, forMainFrameOnly: false))
      owned[page] = address
    }
    let prefixes = serves[page] ?? []
    if !prefixes.isEmpty {
      config.userContentController.add(self, name: "ducktapeSocket")
      let shim = WKUserScript(
        source: InlinePages.shim(prefixes), injectionTime: .atDocumentStart, forMainFrameOnly: true)
      config.userContentController.addUserScript(shim)
    }
    if address.hasPrefix("data:text/html") { owned[page] = address }
    let web = InlineWeb(frame: .zero, configuration: config)
    web.isHidden = true
    web.navigationDelegate = self
    web.uiDelegate = self
    web.allowsBackForwardNavigationGestures = true
    look(web)
    host.addSubview(web)
    views[page] = web
    statuses[page] = -1
    let tell: (WKWebView) -> Void = { [weak self] web in self?.tell(page, web) }
    watching[page] = [
      web.observe(\.url) { web, _ in tell(web) },
      web.observe(\.title) { web, _ in tell(web) },
      web.observe(\.isLoading) { web, _ in tell(web) },
      web.observe(\.canGoBack) { web, _ in tell(web) },
      web.observe(\.canGoForward) { web, _ in tell(web) },
    ]
    guard fenced else {
      web.load(URLRequest(url: url))
      return
    }
    fencing[page] = url
    Fence.rules { [weak self, weak web] result in
      guard let self, let web, let target = self.fencing.removeValue(forKey: page) else { return }
      switch result {
      case .success(let rules):
        content.add(rules)
        web.load(URLRequest(url: target))
      case .failure: self.unfenced(page, address)
      }
    }
  }

  func place(_ page: UInt64, shown: Bool, _ frame: CGRect) {
    guard let web = views[page] else { return }
    web.frame = frame
    web.isHidden = !shown
    cut(web)
  }

  func keepClear(_ rects: [CGRect]) {
    clear = rects
    for web in views.values { cut(web) }
  }

  private func cut(_ web: InlineWeb) {
    let holes = clear.map { web.convert($0, from: web.superview) }.filter { $0.intersects(web.bounds) }
    web.clear = holes
    guard !holes.isEmpty else {
      web.layer.mask = nil
      return
    }
    let path = UIBezierPath(rect: web.bounds)
    for hole in holes { path.append(UIBezierPath(rect: hole)) }
    let mask = CAShapeLayer()
    mask.frame = web.bounds
    mask.path = path.cgPath
    mask.fillRule = .evenOdd
    web.layer.mask = mask
  }

  func go(_ page: UInt64, _ to: UInt8, _ address: String) {
    guard let web = views[page] else { return }
    if fencing[page] != nil {
      if to == 0, let url = URL(string: address) { fencing[page] = url }
      return
    }
    switch to {
    case 0: if let url = URL(string: address) { web.load(URLRequest(url: url)) }
    case 1: web.goBack()
    case 2: web.goForward()
    case 3: web.reload()
    default: web.stopLoading()
    }
  }

  func newWindowsOut(_ page: UInt64, _ takes: Bool) {
    if takes { out.insert(page) } else { out.remove(page) }
  }

  func appearance(dark: Bool, zoom: Double) {
    self.dark = dark
    self.zoom = zoom
    for web in views.values { look(web) }
  }

  func serve(_ page: UInt64, _ prefixes: [String]) {
    serves[page] = prefixes
  }

  func steer(_ page: UInt64, _ socket: UInt32, _ kind: UInt8, _ text: String) {
    guard let at = bridged[socket], at.page == page, let web = views[page] else { return }
    if kind == 2 { forget(socket) }
    let call = ["accept", "message", "close"][Int(min(kind, 2))]
    let args: [Any] = [at.token, at.id, text]
    guard let json = try? JSONSerialization.data(withJSONObject: args), let said = String(data: json, encoding: .utf8)
    else { return }
    web.evaluateJavaScript("globalThis.__ducktapeSockets?.\(call)(...\(said))")
  }

  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    guard message.frameInfo.isMainFrame, let web = message.webView, let page = page(of: web),
      let body = message.body as? [String: Any], let token = body["t"] as? String, let id = body["i"] as? Int,
      let kind = body["k"] as? Int
    else { return }
    let text = body["s"] as? String ?? ""
    let key = "\(page)/\(token)/\(id)"
    switch kind {
    case 0:
      lastSocket += 1
      numbered[key] = lastSocket
      bridged[lastSocket] = (page, token, id)
      heard(page, lastSocket, 0, text)
    case 1:
      if let socket = numbered[key] { heard(page, socket, 1, text) }
    default:
      if let socket = numbered[key] {
        forget(socket)
        heard(page, socket, 2, "")
      }
    }
  }

  private func heard(_ page: UInt64, _ socket: UInt32, _ kind: UInt8, _ text: String) {
    text.withCString { ducktape_pages_socket(page, socket, kind, $0) }
  }

  private func forget(_ socket: UInt32) {
    guard let at = bridged.removeValue(forKey: socket) else { return }
    numbered.removeValue(forKey: "\(at.page)/\(at.token)/\(at.id)")
  }

  private func closeSockets(_ page: UInt64) {
    for (socket, at) in bridged where at.page == page {
      forget(socket)
      heard(page, socket, 2, "")
    }
  }

  private static func shim(_ prefixes: [String]) -> String {
    let data = (try? JSONSerialization.data(withJSONObject: prefixes)) ?? Data("[]".utf8)
    let served = String(data: data, encoding: .utf8) ?? "[]"
    return """
      (() => {
        const served = \(served);
        const token = Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2);
        const post = (k, i, s) => webkit.messageHandlers.ducktapeSocket.postMessage({ t: token, i, k, s });
        const Native = globalThis.WebSocket;
        const open = new Map();
        let next = 0;
        class Bridged extends EventTarget {
          constructor(url) {
            super();
            Object.assign(this, { url, readyState: 0, protocol: "", extensions: "", binaryType: "blob", bufferedAmount: 0 });
            Object.assign(this, { onopen: null, onmessage: null, onclose: null, onerror: null });
            this._id = ++next;
            open.set(this._id, this);
            post(0, this._id, url);
          }
          send(data) {
            if (this.readyState !== 1) throw new DOMException("the socket is not open", "InvalidStateError");
            post(1, this._id, String(data));
          }
          close() {
            if (this.readyState >= 2) return;
            post(2, this._id, "");
            this._closed();
          }
          _fire(event) {
            const handler = this["on" + event.type];
            if (handler) handler.call(this, event);
            this.dispatchEvent(event);
          }
          _accepted() {
            if (this.readyState !== 0) return;
            this.readyState = 1;
            this._fire(new Event("open"));
          }
          _message(text) {
            if (this.readyState === 1) this._fire(new MessageEvent("message", { data: text }));
          }
          _closed() {
            if (this.readyState === 3) return;
            open.delete(this._id);
            this.readyState = 3;
            this._fire(new CloseEvent("close", { code: 1000, wasClean: true }));
          }
        }
        function WebSocket(url, protocols) {
          const address = String(url);
          if (served.some((prefix) => address.startsWith(prefix))) return new Bridged(address);
          return protocols === undefined ? new Native(url) : new Native(url, protocols);
        }
        WebSocket.prototype = Native.prototype;
        for (const [name, value] of [["CONNECTING", 0], ["OPEN", 1], ["CLOSING", 2], ["CLOSED", 3]]) {
          Object.defineProperty(WebSocket, name, { value });
          Object.defineProperty(Bridged.prototype, name, { value });
        }
        globalThis.WebSocket = WebSocket;
        const mine = (from, id) => (from === token ? open.get(id) : undefined);
        Object.defineProperty(globalThis, "__ducktapeSockets", {
          value: Object.freeze({
            accept: (from, id) => mine(from, id)?._accepted(),
            message: (from, id, text) => mine(from, id)?._message(text),
            close: (from, id) => mine(from, id)?._closed(),
          }),
        });
      })();
      """
  }

  func close(_ page: UInt64) {
    closeSockets(page)
    serves.removeValue(forKey: page)
    owned.removeValue(forKey: page)
    fencing.removeValue(forKey: page)
    watching.removeValue(forKey: page)
    statuses.removeValue(forKey: page)
    out.remove(page)
    views.removeValue(forKey: page)?.removeFromSuperview()
  }

  private func unfenced(_ page: UInt64, _ address: String) {
    address.withCString { url in
      "".withCString { title in ducktape_pages_state(page, url, title, 0, 0, 0, 0) }
    }
  }

  private func look(_ web: WKWebView) {
    web.overrideUserInterfaceStyle = dark ? .dark : .light
    web.pageZoom = zoom
  }

  private func page(of web: WKWebView) -> UInt64? {
    views.first { $0.value === web }?.key
  }

  private func tell(_ page: UInt64, _ web: WKWebView) {
    let (loading, back, forward) = (web.isLoading ? 1 : 0, web.canGoBack ? 1 : 0, web.canGoForward ? 1 : 0)
    let status = statuses[page] ?? -1
    (web.url?.absoluteString ?? "").withCString { url in
      (web.title ?? "").withCString { title in
        ducktape_pages_state(page, url, title, UInt8(loading), UInt8(back), UInt8(forward), status)
      }
    }
  }

  private func failed(_ web: WKWebView, _ error: Error) {
    guard let page = page(of: web), (error as NSError).code != NSURLErrorCancelled else { return }
    statuses[page] = 0
    tell(page, web)
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
    decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    let url = action.request.url
    let main = action.targetFrame?.isMainFrame ?? true
    guard main, let page = page(of: webView), !InlinePages.loads(url), url?.scheme != "about",
      owned[page] != url?.absoluteString
    else {
      decisionHandler(.allow)
      return
    }
    decisionHandler(.cancel)
    (url?.absoluteString ?? "").withCString { ducktape_pages_leave(page, $0) }
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor response: WKNavigationResponse,
    decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void
  ) {
    if response.isForMainFrame, let page = page(of: webView), let http = response.response as? HTTPURLResponse {
      statuses[page] = Int32(http.statusCode)
    }
    decisionHandler(.allow)
  }

  func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
    if let page = page(of: webView) { statuses[page] = -1 }
  }

  func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
    if let page = page(of: webView) { closeSockets(page) }
  }

  func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
    if let page = page(of: webView) { tell(page, webView) }
  }

  func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
    failed(webView, error)
  }

  func webView(
    _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error
  ) {
    failed(webView, error)
  }

  func webView(
    _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    guard let page = page(of: webView), let url = action.request.url, InlinePages.loads(url) else { return nil }
    if out.contains(page) {
      url.absoluteString.withCString { ducktape_pages_new_window(page, $0) }
    } else {
      webView.load(action.request)
    }
    return nil
  }
}

final class InlineWeb: WKWebView {
  var clear: [CGRect] = []

  override func hitTest(_ point: CGPoint, with event: UIEvent?) -> UIView? {
    clear.contains { $0.contains(point) } ? nil : super.hitTest(point, with: event)
  }
}

@_cdecl("ducktape_pages_keep_clear")
public func ducktapePagesKeepClear(_ rects: UnsafePointer<Double>, _ count: Int) {
  let numbers = Array(UnsafeBufferPointer(start: rects, count: count * 4))
  let clear = stride(from: 0, to: numbers.count, by: 4).map {
    CGRect(x: numbers[$0], y: numbers[$0 + 1], width: numbers[$0 + 2], height: numbers[$0 + 3])
  }
  DispatchQueue.main.async { InlinePages.shared.keepClear(clear) }
}

@_cdecl("ducktape_pages_open")
public func ducktapePagesOpen(_ page: UInt64, _ address: UnsafePointer<CChar>) {
  let address = String(cString: address)
  DispatchQueue.main.async { InlinePages.shared.open(page, address) }
}

@_cdecl("ducktape_pages_place")
public func ducktapePagesPlace(_ page: UInt64, _ shown: UInt8, _ x: Double, _ y: Double, _ width: Double, _ height: Double) {
  let frame = CGRect(x: x, y: y, width: width, height: height)
  DispatchQueue.main.async { InlinePages.shared.place(page, shown: shown != 0, frame) }
}

@_cdecl("ducktape_pages_go")
public func ducktapePagesGo(_ page: UInt64, _ to: UInt8, _ address: UnsafePointer<CChar>) {
  let address = String(cString: address)
  DispatchQueue.main.async { InlinePages.shared.go(page, to, address) }
}

@_cdecl("ducktape_pages_new_windows_out")
public func ducktapePagesNewWindowsOut(_ page: UInt64, _ out: UInt8) {
  DispatchQueue.main.async { InlinePages.shared.newWindowsOut(page, out != 0) }
}

@_cdecl("ducktape_pages_appearance")
public func ducktapePagesAppearance(_ dark: UInt8, _ zoom: Double) {
  DispatchQueue.main.async { InlinePages.shared.appearance(dark: dark != 0, zoom: zoom) }
}

@_cdecl("ducktape_pages_serve")
public func ducktapePagesServe(_ page: UInt64, _ prefixes: UnsafePointer<CChar>) {
  let prefixes = String(cString: prefixes).split(separator: "\n").map(String.init)
  DispatchQueue.main.async { InlinePages.shared.serve(page, prefixes) }
}

@_cdecl("ducktape_pages_steer")
public func ducktapePagesSteer(_ page: UInt64, _ socket: UInt32, _ kind: UInt8, _ text: UnsafePointer<CChar>) {
  let text = String(cString: text)
  DispatchQueue.main.async { InlinePages.shared.steer(page, socket, kind, text) }
}

@_cdecl("ducktape_pages_close")
public func ducktapePagesClose(_ page: UInt64) {
  DispatchQueue.main.async { InlinePages.shared.close(page) }
}
