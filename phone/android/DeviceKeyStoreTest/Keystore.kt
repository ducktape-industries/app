// The pieces of `android.security.keystore` the device key store names, for its test.
package android.security.keystore

import java.security.spec.AlgorithmParameterSpec
import java.security.spec.KeySpec

object KeyProperties {
  const val PURPOSE_ENCRYPT = 1
  const val PURPOSE_DECRYPT = 2
  const val PURPOSE_SIGN = 4
  const val DIGEST_NONE = "NONE"
  const val BLOCK_MODE_GCM = "GCM"
  const val ENCRYPTION_PADDING_NONE = "NoPadding"
  const val KEY_ALGORITHM_EC = "EC"
  const val KEY_ALGORITHM_AES = "AES"
  const val SECURITY_LEVEL_UNKNOWN_SECURE = -1
  const val SECURITY_LEVEL_SOFTWARE = 0
  const val SECURITY_LEVEL_TRUSTED_ENVIRONMENT = 1
  const val SECURITY_LEVEL_STRONGBOX = 2
}

class KeyInfo(val isInsideSecureHardware: Boolean, val securityLevel: Int) : KeySpec

class KeyGenParameterSpec(val alias: String) : AlgorithmParameterSpec {
  class Builder(private val alias: String, purposes: Int) {
    fun setAlgorithmParameterSpec(spec: AlgorithmParameterSpec) = this
    fun setDigests(vararg digests: String) = this
    fun setUserAuthenticationRequired(required: Boolean) = this
    fun setBlockModes(vararg modes: String) = this
    fun setEncryptionPaddings(vararg paddings: String) = this
    fun setKeySize(bits: Int) = this
    fun build() = KeyGenParameterSpec(alias)
  }
}
