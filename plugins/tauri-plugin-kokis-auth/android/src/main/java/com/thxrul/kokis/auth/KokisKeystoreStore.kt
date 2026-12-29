package com.thxrul.kokis.auth

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed `AndroidKeyStore` AES-256-GCM secret storage.
 *
 * Stores encrypted entries in `Context.MODE_PRIVATE` SharedPreferences (`kokis_auth_secure_store`)
 * formatted as `v1:<base64(12-byte IV || ciphertext || 16-byte GCM tag)>`, binding each entry's
 * key name as GCM Additional Authenticated Data (AAD) so ciphertext blobs cannot be swapped
 * across keys. Never logs plaintext values and never falls back to plaintext storage.
 */
class KokisKeystoreStore(context: Context) {

    private val appContext: Context = context.applicationContext
    private val prefs: SharedPreferences =
        appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
    private val lock = Any()

    /**
     * Reads and decrypts the secret stored under [key], or returns `null` when absent.
     *
     * @throws IllegalArgumentException if [key] fails validation.
     * @throws IllegalStateException if Android Keystore is unavailable/locked or decryption fails.
     */
    fun read(key: String): String? {
        require(isValidSecretKey(key)) { "Invalid secret key" }

        synchronized(lock) {
            val stored = prefs.getString(key, null) ?: return null
            if (!stored.startsWith(BLOB_PREFIX)) {
                throw IllegalStateException("Stored secret entry has unsupported format")
            }

            val combined = try {
                Base64.decode(stored.removePrefix(BLOB_PREFIX), Base64.NO_WRAP)
            } catch (_: IllegalArgumentException) {
                throw IllegalStateException("Stored secret entry is corrupted")
            }

            if (combined.size < GCM_IV_LENGTH_BYTES + GCM_TAG_LENGTH_BYTES) {
                throw IllegalStateException("Stored secret entry is truncated")
            }

            val iv = combined.copyOfRange(0, GCM_IV_LENGTH_BYTES)
            val ciphertext = combined.copyOfRange(GCM_IV_LENGTH_BYTES, combined.size)

            val masterKey = loadExistingMasterKey()
                ?: throw IllegalStateException("Android Keystore master key is unavailable")

            val plaintext = try {
                val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
                cipher.init(
                    Cipher.DECRYPT_MODE,
                    masterKey,
                    GCMParameterSpec(GCM_TAG_LENGTH_BITS, iv)
                )
                cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
                cipher.doFinal(ciphertext)
            } catch (_: AEADBadTagException) {
                throw IllegalStateException("Stored secret failed integrity verification")
            } catch (_: GeneralSecurityException) {
                throw IllegalStateException("Android Keystore decryption failed")
            } catch (_: RuntimeException) {
                throw IllegalStateException("Android Keystore is locked or unavailable")
            }

            return try {
                String(plaintext, Charsets.UTF_8)
            } finally {
                plaintext.fill(0)
            }
        }
    }

    /**
     * Encrypts and stores [value] under [key] using hardware-backed AES-256-GCM.
     *
     * @throws IllegalArgumentException if [key] or [value] fails validation.
     * @throws IllegalStateException if Android Keystore is unavailable/locked or persistence fails.
     */
    fun write(key: String, value: String) {
        require(isValidSecretKey(key)) { "Invalid secret key" }
        require(isValidSecretValue(value)) { "Invalid secret value" }

        synchronized(lock) {
            val masterKey = getOrCreateMasterKey()
            val plaintext = value.toByteArray(Charsets.UTF_8)

            val combined = try {
                val cipher = Cipher.getInstance(AES_GCM_TRANSFORMATION)
                cipher.init(Cipher.ENCRYPT_MODE, masterKey)
                val iv = cipher.iv
                    ?: throw IllegalStateException("Android Keystore cipher did not produce an IV")
                if (iv.size != GCM_IV_LENGTH_BYTES) {
                    throw IllegalStateException("Unexpected AES-GCM IV length")
                }
                cipher.updateAAD(key.toByteArray(Charsets.UTF_8))
                val ciphertext = cipher.doFinal(plaintext)
                ByteArray(iv.size + ciphertext.size).also { out ->
                    System.arraycopy(iv, 0, out, 0, iv.size)
                    System.arraycopy(ciphertext, 0, out, iv.size, ciphertext.size)
                }
            } catch (ex: IllegalStateException) {
                throw ex
            } catch (_: GeneralSecurityException) {
                throw IllegalStateException("Android Keystore encryption failed")
            } catch (_: RuntimeException) {
                throw IllegalStateException("Android Keystore is locked or unavailable")
            } finally {
                plaintext.fill(0)
            }

            val encoded = Base64.encodeToString(combined, Base64.NO_WRAP)
            val persisted = prefs.edit().putString(key, "$BLOB_PREFIX$encoded").commit()
            if (!persisted) {
                throw IllegalStateException("Failed to persist encrypted secret")
            }
        }
    }

    /**
     * Deletes any stored entry for [key]. Succeeds cleanly if absent.
     *
     * @throws IllegalArgumentException if [key] fails validation.
     * @throws IllegalStateException if SharedPreferences commit fails.
     */
    fun delete(key: String) {
        require(isValidSecretKey(key)) { "Invalid secret key" }

        synchronized(lock) {
            val removed = prefs.edit().remove(key).commit()
            if (!removed) {
                throw IllegalStateException("Failed to delete secret entry")
            }
        }
    }

    private fun loadExistingMasterKey(): SecretKey? {
        return try {
            val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            if (!keyStore.containsAlias(MASTER_KEY_ALIAS)) {
                null
            } else {
                val entry = keyStore.getEntry(MASTER_KEY_ALIAS, null) as? KeyStore.SecretKeyEntry
                entry?.secretKey
            }
        } catch (_: Exception) {
            throw IllegalStateException("Android Keystore is locked or unavailable")
        }
    }

    private fun getOrCreateMasterKey(): SecretKey {
        loadExistingMasterKey()?.let { return it }

        return try {
            val keyGenerator = KeyGenerator.getInstance(
                KeyProperties.KEY_ALGORITHM_AES,
                ANDROID_KEYSTORE
            )
            val spec = KeyGenParameterSpec.Builder(
                MASTER_KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(AES_KEY_SIZE_BITS)
                .setRandomizedEncryptionRequired(true)
                .build()
            keyGenerator.init(spec)
            keyGenerator.generateKey()
        } catch (_: Exception) {
            throw IllegalStateException("Failed to initialize Android Keystore master key")
        }
    }

    companion object {
        const val MASTER_KEY_ALIAS = "com.thxrul.kokis.auth.master_key"
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val PREFS_NAME = "kokis_auth_secure_store"
        private const val BLOB_PREFIX = "v1:"
        private const val AES_GCM_TRANSFORMATION = "AES/GCM/NoPadding"
        private const val AES_KEY_SIZE_BITS = 256
        private const val GCM_IV_LENGTH_BYTES = 12
        private const val GCM_TAG_LENGTH_BITS = 128
        private const val GCM_TAG_LENGTH_BYTES = GCM_TAG_LENGTH_BITS / 8
    }
}
