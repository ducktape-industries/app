// The pieces of `android.system` the device key store calls, for its test.
package android.system

import java.io.FileDescriptor

object OsConstants {
  const val O_RDONLY = 0
}

object Os {
  fun open(path: String, flags: Int, mode: Int): FileDescriptor = FileDescriptor()
  fun fsync(file: FileDescriptor) = Unit
  fun close(file: FileDescriptor) = Unit
}
