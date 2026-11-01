import AppIntents
import Foundation

/// A Live Activity's button: one pick of the notice it shows, answered as the person on this phone. It runs in the
/// app, which hands the answer to the program's view as a notice's action does.
@available(iOS 17.0, *)
struct AnswerAsk: LiveActivityIntent {
  static var title: LocalizedStringResource = "Answer"
  static var isDiscoverable = false
  static var openAppWhenRun = false
  static var authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication
  static var answer: ((_ notice: String, _ tag: String, _ key: String) -> Void)?

  @Parameter(title: "Notice") var notice: String
  @Parameter(title: "Tag") var tag: String
  @Parameter(title: "Answer") var key: String

  init() {}

  init(notice: String, tag: String, key: String) {
    self.notice = notice
    self.tag = tag
    self.key = key
  }

  func perform() async throws -> some IntentResult {
    let (notice, tag, key) = (notice, tag, key)
    await MainActor.run { Self.answer?(notice, tag, key) }
    return .result()
  }
}
