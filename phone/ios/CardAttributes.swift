import ActivityKit
import Foundation

/// A card of the lock screen as ActivityKit keeps it: `Cards.swift` puts it up, `Widgets/ProgressCard.swift` draws it.
@available(iOS 16.2, *)
struct CardAttributes: ActivityAttributes {
  /// One move of it, as pushd spells it in a push (`content-state`): the stage under way in the clear, and in `wake` the
  /// words only this card opens.
  struct ContentState: Codable, Hashable {
    let at: UInt32
    let wake: String
  }

  /// `crates/wake`'s `Card` as JSON, which Swift hands back as it is.
  let card: String
  /// Whose work it shows, a small JPEG; empty where they have no face.
  let face: Data
}
