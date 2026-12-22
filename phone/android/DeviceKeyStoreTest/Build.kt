// The pieces of `android.os` the device key store reads, for its test, which picks the Android it plays.
package android.os

object Build {
  object VERSION {
    var SDK_INT = 0
  }

  object VERSION_CODES {
    const val S = 31
    const val TIRAMISU = 33
  }
}
