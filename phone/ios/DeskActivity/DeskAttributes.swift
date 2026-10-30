import ActivityKit
import Foundation

/// The Live Activity of what waits on you: one per account, started, updated and ended by pushd's pushes
/// (`WaitingOnYou` in crates/pushd/src/push.rs), showing how many asks wait and the oldest one's words and link.
@available(iOS 16.1, *)
struct DeskAttributes: ActivityAttributes {
  struct ContentState: Codable, Hashable {
    var count: Int
    var title: String
    var body: String
    var link: String
  }
}
