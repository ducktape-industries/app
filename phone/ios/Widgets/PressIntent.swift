import AppIntents

/// One press on a widget's button. iOS runs it in the app, without opening it, since it is an intent a card of the lock
/// screen may have too: a widget holds only the key this phone reads its notices with, and signs nothing.
@available(iOS 17.0, *)
struct PressIntent: LiveActivityIntent {
  static let title: LocalizedStringResource = "Answer"
  static let isDiscoverable = false
  static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication

  /// The app's, set as it starts.
  static var sends: ((PressIntent) async -> Void)?

  @Parameter(title: "Answer")
  var says: String

  @Parameter(title: "Network")
  var chain: String

  @Parameter(title: "Program")
  var program: String

  @Parameter(title: "Op")
  var op: String

  init() {}

  init(says: String, chain: String, program: String, op: String) {
    self.says = says
    self.chain = chain
    self.program = program
    self.op = op
  }

  func perform() async throws -> some IntentResult {
    await Self.sends?(self)
    return .result()
  }
}
