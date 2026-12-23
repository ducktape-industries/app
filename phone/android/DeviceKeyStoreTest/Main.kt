// `make -C phone android-store-test`: the Kotlin device key store on a Keystore this file plays, which can stop answering.
// While it does, `getCertificate` and `containsAlias` answer none; `getKey` throws from Android 12 and answers none before.
package industries.ducktape.devicekey.test

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import industries.ducktape.devicekey.DeviceKeyStore
import java.io.InputStream
import java.io.OutputStream
import java.nio.file.Files
import java.security.Key
import java.security.KeyPairGenerator
import java.security.KeyStoreSpi
import java.security.Provider
import java.security.PublicKey
import java.security.SecureRandom
import java.security.Security
import java.security.UnrecoverableKeyException
import java.security.cert.Certificate
import java.security.spec.AlgorithmParameterSpec
import java.util.Collections
import java.util.Date
import java.util.Enumeration
import javax.crypto.KeyGeneratorSpi
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec
import kotlin.system.exitProcess

object Keystore {
  val keys = mutableMapOf<String, Key>()
  val certificates = mutableMapOf<String, Certificate>()
  var answers = true
}

class KeptCertificate(private val key: PublicKey) : Certificate("X.509") {
  override fun getEncoded(): ByteArray = key.encoded
  override fun getPublicKey(): PublicKey = key
  override fun toString(): String = "kept"
  override fun verify(key: PublicKey) = Unit
  override fun verify(key: PublicKey, provider: String) = Unit
}

class PlayedKeyStore : KeyStoreSpi() {
  override fun engineGetKey(alias: String, password: CharArray?): Key? {
    if (Keystore.answers) return Keystore.keys[alias]
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return null
    throw UnrecoverableKeyException("Keystore did not answer")
  }

  override fun engineGetCertificate(alias: String): Certificate? = Keystore.certificates[alias].takeIf { Keystore.answers }
  override fun engineContainsAlias(alias: String): Boolean = Keystore.answers && alias in Keystore.keys
  override fun engineLoad(stream: InputStream?, password: CharArray?) = Unit
  override fun engineGetCertificateChain(alias: String): Array<Certificate>? = null
  override fun engineGetCreationDate(alias: String): Date? = null
  override fun engineSetKeyEntry(alias: String, key: Key, password: CharArray?, chain: Array<Certificate>?) = Unit
  override fun engineSetKeyEntry(alias: String, key: ByteArray, chain: Array<Certificate>?) = Unit
  override fun engineSetCertificateEntry(alias: String, certificate: Certificate) = Unit
  override fun engineDeleteEntry(alias: String) = Unit
  override fun engineAliases(): Enumeration<String> = Collections.enumeration(Keystore.keys.keys)
  override fun engineSize(): Int = Keystore.keys.size
  override fun engineIsKeyEntry(alias: String): Boolean = engineContainsAlias(alias)
  override fun engineIsCertificateEntry(alias: String): Boolean = false
  override fun engineGetCertificateAlias(certificate: Certificate): String? = null
  override fun engineStore(stream: OutputStream?, password: CharArray?) = Unit
}

class PlayedSecrets : KeyGeneratorSpi() {
  private lateinit var alias: String

  override fun engineInit(random: SecureRandom?) = Unit
  override fun engineInit(size: Int, random: SecureRandom?) = Unit
  override fun engineInit(spec: AlgorithmParameterSpec, random: SecureRandom?) {
    alias = (spec as KeyGenParameterSpec).alias
  }

  override fun engineGenerateKey(): SecretKey {
    val key = SecretKeySpec(ByteArray(32).also { SecureRandom().nextBytes(it) }, "AES")
    Keystore.keys[alias] = key
    return key
  }
}

class PlayedProvider : Provider("AndroidKeyStore", "1", "the Keystore this test plays") {
  init {
    put("KeyStore.AndroidKeyStore", PlayedKeyStore::class.java.name)
    put("KeyGenerator.AES", PlayedSecrets::class.java.name)
  }
}

const val ALIAS = "ducktape:device-key:testkit"
const val MOVED_ALIAS = "ducktape:device-key-mldsa65:testkit"

fun expect(holds: Boolean, what: String) = check(holds) { "not so: $what" }

fun expectRefused(ask: String, asked: () -> Unit) = expect(runCatching(asked).isFailure, "$ask is refused")

fun whileKeystoreDoesNotAnswer(asks: () -> Unit) {
  val kept = Keystore.keys.toMap()
  Keystore.answers = false
  val outcome = runCatching(asks)
  Keystore.answers = true
  expect(Keystore.keys == kept, "no key was replaced")
  outcome.getOrThrow()
}

fun keepAnEarlierBuildsKey() {
  if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
    DeviceKeyStore.seed(ALIAS)
    return
  }
  val pair = KeyPairGenerator.getInstance("Ed25519").generateKeyPair()
  Keystore.keys[ALIAS] = pair.private
  Keystore.certificates[ALIAS] = KeptCertificate(pair.public)
}

fun keptOverASilence(android: Int) {
  Build.VERSION.SDK_INT = android
  keepAnEarlierBuildsKey()
  val key = DeviceKeyStore.publicKey(ALIAS)
  val seed = DeviceKeyStore.seed(MOVED_ALIAS)
  DeviceKeyStore.secretSet("a view's secret", byteArrayOf(1))
  whileKeystoreDoesNotAnswer {
    expectRefused("publicKey") { DeviceKeyStore.publicKey(ALIAS) }
    expectRefused("sign") { DeviceKeyStore.sign(ALIAS, byteArrayOf()) }
    expectRefused("seed") { DeviceKeyStore.seed(MOVED_ALIAS) }
    expectRefused("a new seed") { DeviceKeyStore.seed("$MOVED_ALIAS+2") }
    expectRefused("secretGet") { DeviceKeyStore.secretGet("a view's secret") }
    expectRefused("secretSet") { DeviceKeyStore.secretSet("another secret", byteArrayOf(2)) }
  }
  expect(DeviceKeyStore.publicKey(ALIAS).contentEquals(key), "the key is the one an earlier build made")
  expect(DeviceKeyStore.seed(MOVED_ALIAS).contentEquals(seed), "the seed is the one made first")
  expect(DeviceKeyStore.secretGet("a view's secret").contentEquals(byteArrayOf(1)), "the secret is the one kept")
}

fun noClassicalKeyIsMade(android: Int) {
  Build.VERSION.SDK_INT = android
  expectRefused("publicKey") { DeviceKeyStore.publicKey(ALIAS) }
  expect(!DeviceKeyStore.exists(ALIAS), "no key was made")
  expect(Keystore.keys.isEmpty(), "Keystore was asked for no key")
}

val CASES = mapOf<String, () -> Unit>(
  "Android 14: Keystore stops answering, then answers" to { keptOverASilence(34) },
  "Android 9: Keystore stops answering, then answers" to { keptOverASilence(28) },
  "Android 14: a key that did not answer is not said to be absent" to {
    Build.VERSION.SDK_INT = 34
    keepAnEarlierBuildsKey()
    whileKeystoreDoesNotAnswer { expectRefused("exists") { DeviceKeyStore.exists(ALIAS) } }
    expect(DeviceKeyStore.exists(ALIAS), "the key is there")
    expect(!DeviceKeyStore.exists("$ALIAS+2"), "a key never made is not")
  },
  "Android 14: asking for a classical key that is not there makes none" to { noClassicalKeyIsMade(34) },
  "Android 9: asking for a classical key that is not there makes none" to { noClassicalKeyIsMade(28) },
)

fun main() {
  Security.addProvider(PlayedProvider())
  var failed = 0
  for ((name, case) in CASES) {
    Keystore.keys.clear()
    Keystore.certificates.clear()
    DeviceKeyStore.sealedDir = Files.createTempDirectory("device-keys").resolve("device-keys").toFile()
    val outcome = runCatching(case)
    outcome.exceptionOrNull()?.let { println("  $it") }
    failed += if (outcome.isSuccess) 0 else 1
    println("${if (outcome.isSuccess) "ok" else "FAILED"}: $name")
  }
  exitProcess(if (failed == 0) 0 else 1)
}
