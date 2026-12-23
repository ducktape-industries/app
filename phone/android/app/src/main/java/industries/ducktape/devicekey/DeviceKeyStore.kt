package industries.ducktape.devicekey

import android.os.Build
import android.system.Os
import android.system.OsConstants
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyInfo
import android.security.keystore.KeyProperties
import com.google.crypto.tink.subtle.Ed25519Sign
import java.io.File
import java.io.FileOutputStream
import java.nio.file.Files
import java.nio.file.NoSuchFileException
import java.security.GeneralSecurityException
import java.security.KeyFactory
import java.security.KeyStore
import java.security.MessageDigest
import java.security.PrivateKey
import java.security.SecureRandom
import java.security.Signature
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.SecretKeyFactory
import javax.crypto.spec.GCMParameterSpec

/**
 * This device's keys, one per keyring alias. The Rust core calls these over JNI.
 *
 * The key this app makes is the seed of an ML-DSA-65 key ([seed]), sealed by a Keystore AES-GCM key in
 * app-private storage (bound to its alias) and opened into this process's memory only to sign.
 *
 * The Ed25519 key an earlier build made is read ([publicKey], [sign]) and never made. It is Keystore's
 * own where that build found the curve there (Android 13, API 33, and up), else a seed sealed the same way.
 */
object DeviceKeyStore {
  /** Loading the class loads the core's library and hands Rust this class (see `key.rs`). */
  val started: Boolean

  /** Where sealed seeds are kept; set as the process starts (`App`), before anything asks for a key. */
  @Volatile var sealedDir: File? = null

  init {
    System.loadLibrary("ducktape_phone")
    attach()
    started = true
  }

  @JvmStatic private external fun attach()

  private const val SEAL_ALIAS = "ducktape:device-key-seal"
  private val keystore: KeyStore by lazy { KeyStore.getInstance("AndroidKeyStore").apply { load(null) } }

  /** The 32-byte Ed25519 public key an earlier build kept under [alias]. Throws where there is none. */
  @JvmStatic
  @Synchronized
  fun publicKey(alias: String): ByteArray {
    unseal(alias)?.let { seed -> return seed.wiped { Ed25519Sign.KeyPair.newKeyPairFromSeed(it).publicKey } }
    checkNotNull(keystore.getKey(alias, null)) { "no device key under $alias" }
    val certificate = checkNotNull(keystore.getCertificate(alias)) { "Keystore did not answer the public key under $alias" }
    return lastBytes(certificate.publicKey.encoded)
  }

  /** PureEdDSA over [message] (the caller has already applied the namespace). 64 bytes. */
  @JvmStatic
  fun sign(alias: String, message: ByteArray): ByteArray {
    unseal(alias)?.let { seed -> return seed.wiped { Ed25519Sign(it).sign(message) } }
    val key = keystore.getKey(alias, null) as? PrivateKey ?: error("no device key under $alias")
    return Signature.getInstance("Ed25519").run {
      initSign(key)
      update(message)
      sign()
    }
  }

  @JvmStatic
  fun exists(alias: String): Boolean = bytesOf(sealed(alias)) != null || keystore.getKey(alias, null) != null

  /**
   * Where the key under [alias] is kept, never a byte of it: `sealed` (a software seed that a Keystore key seals)
   * or Keystore's own, and `level`, the security level of the Keystore key that holds or seals it: `strongbox`,
   * `tee`, `secure` (secure hardware, which one not said), `software` or `unknown`.
   */
  @JvmStatic
  @Synchronized
  fun storage(alias: String): Map<String, Any> {
    val sealed = bytesOf(sealed(alias)) != null
    val info = if (sealed) {
      val key = keystore.getKey(SEAL_ALIAS, null) as? SecretKey ?: error("no seal key")
      SecretKeyFactory.getInstance(key.algorithm, "AndroidKeyStore").getKeySpec(key, KeyInfo::class.java) as KeyInfo
    } else {
      val key = keystore.getKey(alias, null) as? PrivateKey ?: error("no device key under $alias")
      // the key answers "EdDSA", which AndroidKeyStore has no KeyFactory for; it was made under EC
      KeyFactory.getInstance(KeyProperties.KEY_ALGORITHM_EC, "AndroidKeyStore").getKeySpec(key, KeyInfo::class.java)
    }
    return mapOf("sealed" to sealed, "level" to level(info))
  }

  @JvmStatic
  @Synchronized
  fun secretGet(name: String): ByteArray? {
    val bytes = bytesOf(secretFile(name)) ?: return null
    try {
      val cipher = Cipher.getInstance("AES/GCM/NoPadding")
      cipher.init(Cipher.DECRYPT_MODE, keyThatSealed(), GCMParameterSpec(128, bytes, 0, 12))
      cipher.updateAAD(name.toByteArray(Charsets.UTF_8))
      return cipher.doFinal(bytes, 12, bytes.size - 12)
    } catch (refused: GeneralSecurityException) {
      throw IllegalStateException("could not open the secret (${refused.javaClass.simpleName})", refused)
    }
  }

  @JvmStatic
  @Synchronized
  fun secretSet(name: String, value: ByteArray) {
    val sealed = try {
      val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply {
        init(Cipher.ENCRYPT_MODE, keyToSealWith())
        updateAAD(name.toByteArray(Charsets.UTF_8))
      }
      cipher.iv + cipher.doFinal(value)
    } catch (refused: GeneralSecurityException) {
      throw IllegalStateException("could not seal the secret (${refused.javaClass.simpleName})", refused)
    }
    keep(secretFile(name), sealed, "the secret")
  }

  @JvmStatic
  @Synchronized
  fun secretRemove(name: String) {
    val file = secretFile(name)
    check(!file.exists() || file.delete()) { "could not remove the secret" }
  }

  private fun folder(): File = checkNotNull(sealedDir) { "the device key store has no folder yet" }

  private fun secretFolder(): File = File(folder(), "view-secrets")

  private fun secretFile(name: String): File {
    val digest = MessageDigest.getInstance("SHA-256").digest(name.toByteArray(Charsets.UTF_8))
    return File(secretFolder(), digest.joinToString("") { "%02x".format(it) })
  }

  private fun level(info: KeyInfo): String {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
      @Suppress("DEPRECATION")
      return if (info.isInsideSecureHardware) "secure" else "software"
    }
    return when (info.securityLevel) {
      KeyProperties.SECURITY_LEVEL_STRONGBOX -> "strongbox"
      KeyProperties.SECURITY_LEVEL_TRUSTED_ENVIRONMENT -> "tee"
      KeyProperties.SECURITY_LEVEL_UNKNOWN_SECURE -> "secure"
      KeyProperties.SECURITY_LEVEL_SOFTWARE -> "software"
      else -> "unknown"
    }
  }

  @JvmStatic
  @Synchronized
  fun seed(alias: String): ByteArray = unseal(alias) ?: keepNewSeed(alias)

  private fun keepNewSeed(alias: String): ByteArray {
    val seed = ByteArray(32).also { SecureRandom().nextBytes(it) }
    val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply {
      init(Cipher.ENCRYPT_MODE, keyToSealWith())
      updateAAD(alias.toByteArray(Charsets.UTF_8))
    }
    keep(sealed(alias), cipher.iv + cipher.doFinal(seed), "the device key")
    return seed
  }

  /**
   * Writes [bytes] as [file] whole or not at all: a temp file, synced, renamed over it, and the
   * folder synced, so a power cut never leaves a short file that [unseal] would refuse for good.
   */
  private fun keep(file: File, bytes: ByteArray, what: String) {
    val dir = file.parentFile!!.apply { mkdirs() }
    val temp = File(dir, file.name + ".tmp")
    FileOutputStream(temp).use { out ->
      out.write(bytes)
      out.fd.sync()
    }
    check(temp.renameTo(file)) { "could not keep $what" }
    val folder = Os.open(dir.path, OsConstants.O_RDONLY, 0)
    try {
      Os.fsync(folder)
    } finally {
      Os.close(folder)
    }
  }

  /** The seed sealed under [alias], or null when that key is Keystore's (or not made yet). */
  private fun unseal(alias: String): ByteArray? {
    val bytes = bytesOf(sealed(alias)) ?: return null
    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
    cipher.init(Cipher.DECRYPT_MODE, keyThatSealed(), GCMParameterSpec(128, bytes, 0, 12))
    cipher.updateAAD(alias.toByteArray(Charsets.UTF_8))
    return cipher.doFinal(bytes, 12, bytes.size - 12)
  }

  /** [use] of this seed, then the seed zeroed, whatever [use] did. */
  private inline fun <T> ByteArray.wiped(use: (ByteArray) -> T): T =
    try {
      use(this)
    } finally {
      fill(0)
    }

  private fun sealed(alias: String): File = File(folder(), alias.replace(':', '_') + ".sealed")

  private fun bytesOf(file: File): ByteArray? =
    try {
      Files.readAllBytes(file.toPath())
    } catch (none: NoSuchFileException) {
      null
    }

  private fun namesIn(dir: File): List<String> =
    try {
      Files.newDirectoryStream(dir.toPath()).use { files -> files.map { it.fileName.toString() } }
    } catch (none: NoSuchFileException) {
      emptyList()
    }

  private fun anythingIsSealed(): Boolean {
    val seedIsSealed = namesIn(folder()).any { it.endsWith(".sealed") }
    val secretIsSealed = namesIn(secretFolder()).any { !it.endsWith(".tmp") }
    return seedIsSealed || secretIsSealed
  }

  private fun sealKey(): SecretKey? = keystore.getKey(SEAL_ALIAS, null) as? SecretKey

  private fun keyThatSealed(): SecretKey = checkNotNull(sealKey()) { "Keystore did not answer the key that seals this device's keys" }

  private fun keyToSealWith(): SecretKey {
    if (anythingIsSealed()) return keyThatSealed()
    sealKey()?.let { return it }
    val spec = KeyGenParameterSpec.Builder(SEAL_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
      .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
      .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
      .setKeySize(256)
      .build()
    return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
      init(spec)
      generateKey()
    }
  }

  /** An X.509 SubjectPublicKeyInfo's Ed25519 key: its last 32 bytes. */
  private fun lastBytes(encoded: ByteArray): ByteArray = encoded.copyOfRange(encoded.size - 32, encoded.size)
}
