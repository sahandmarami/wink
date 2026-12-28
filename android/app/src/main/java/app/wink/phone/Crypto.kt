package app.wink.phone

import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/** The same envelope as Wink's phone.rs: nonce(12) | AES-256-GCM ciphertext | tag(16). */
object Crypto {
    private val rnd = SecureRandom()

    const val AAD_MANIFEST = "wink-m"
    const val AAD_UP = "wink-p:up"      // phone → PC pointer (bot description)
    const val AAD_DOWN = "wink-p:down"  // PC → phone pointer (bot short description)
    fun chunkAad(id: String, i: Int) = "wink-c:$id:$i"

    fun random(n: Int): ByteArray = ByteArray(n).also { rnd.nextBytes(it) }
    fun randomHex(n: Int): String = hex(random(n))

    fun seal(key: ByteArray, aad: String, plain: ByteArray, off: Int = 0, len: Int = plain.size): ByteArray {
        val iv = random(12)
        val c = Cipher.getInstance("AES/GCM/NoPadding")
        c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, iv))
        c.updateAAD(aad.toByteArray())
        val ct = c.doFinal(plain, off, len)
        return iv + ct
    }

    fun open(key: ByteArray, aad: String, data: ByteArray): ByteArray? {
        if (data.size < 28) return null
        return try {
            val c = Cipher.getInstance("AES/GCM/NoPadding")
            c.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "AES"), GCMParameterSpec(128, data, 0, 12))
            c.updateAAD(aad.toByteArray())
            c.doFinal(data, 12, data.size - 12)
        } catch (e: Exception) {
            null
        }
    }

    fun hmacHex(secret: String, msg: String): String {
        val m = Mac.getInstance("HmacSHA256")
        m.init(SecretKeySpec(secret.toByteArray(), "HmacSHA256"))
        return hex(m.doFinal(msg.toByteArray()))
    }

    fun sha256Hex(b: ByteArray): String = hex(MessageDigest.getInstance("SHA-256").digest(b))

    fun hex(b: ByteArray): String {
        val sb = StringBuilder(b.size * 2)
        for (x in b) sb.append(String.format("%02x", x.toInt() and 0xff))
        return sb.toString()
    }

    fun b64(b: ByteArray): String = java.util.Base64.getEncoder().encodeToString(b)
    fun unb64(s: String): ByteArray? = try { java.util.Base64.getDecoder().decode(s.trim()) } catch (e: Exception) { null }
}
