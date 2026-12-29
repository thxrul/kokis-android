package com.thxrul.kokis.auth

import android.app.Activity
import android.os.Handler
import android.os.Looper
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

@InvokeArg
class SecretKeyArgs {
    var key: String = ""
}

@InvokeArg
class SecretWriteArgs {
    var key: String = ""
    var value: String = ""

    override fun toString(): String = "SecretWriteArgs(key=$key, value=<redacted>)"
}

@InvokeArg
class BeginLoginArgs {
    var url: String = ""
}

@InvokeArg
class CloseLoginArgs {
    var clearCookies: Boolean = false
}

@InvokeArg
class ExportFileArgs {
    var sourcePath: String = ""
    var suggestedName: String = ""
    var mimeType: String = "application/octet-stream"
}

/**
 * Tauri v2 Android auth, AndroidKeyStore AES-256-GCM secret store, isolated WebView login sheet,
 * and MediaStore Downloads exporter plugin (`com.thxrul.kokis.auth.KokisAuthPlugin`).
 */
@TauriPlugin
class KokisAuthPlugin(private val activity: Activity) : Plugin(activity) {

    private val appContext = activity.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val keystoreStore = KokisKeystoreStore(appContext)
    private val ioExecutor: ExecutorService = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "kokis-auth-io").apply { isDaemon = true }
    }

    private val loginSheet = KokisLoginSheet(
        onLoginReady = {
            emitLoginReady()
        }
    )

    @Command
    fun secretRead(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SecretKeyArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid secretRead arguments")
            return
        }

        if (!isValidSecretKey(args.key)) {
            invoke.reject("Invalid secret key")
            return
        }

        runOnIoThread(invoke) {
            try {
                val secretValue = keystoreStore.read(args.key)
                val result = JSObject().apply {
                    if (secretValue != null) {
                        put("value", secretValue)
                    } else {
                        put("value", JSONObject.NULL)
                    }
                }
                invoke.resolve(result)
            } catch (ex: IllegalArgumentException) {
                invoke.reject(ex.message ?: "Invalid secret key")
            } catch (ex: IllegalStateException) {
                invoke.reject(ex.message ?: "Android Keystore read failed")
            } catch (_: Exception) {
                invoke.reject("Android Keystore read failed")
            }
        }
    }

    @Command
    fun secretWrite(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SecretWriteArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid secretWrite arguments")
            return
        }

        if (!isValidSecretKey(args.key)) {
            invoke.reject("Invalid secret key")
            return
        }
        if (!isValidSecretValue(args.value)) {
            invoke.reject("Invalid secret value")
            return
        }

        runOnIoThread(invoke) {
            try {
                keystoreStore.write(args.key, args.value)
                invoke.resolve(okResponse())
            } catch (ex: IllegalArgumentException) {
                invoke.reject(ex.message ?: "Invalid secret entry")
            } catch (ex: IllegalStateException) {
                invoke.reject(ex.message ?: "Android Keystore write failed")
            } catch (_: Exception) {
                invoke.reject("Android Keystore write failed")
            }
        }
    }

    @Command
    fun secretDelete(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SecretKeyArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid secretDelete arguments")
            return
        }

        if (!isValidSecretKey(args.key)) {
            invoke.reject("Invalid secret key")
            return
        }

        runOnIoThread(invoke) {
            try {
                keystoreStore.delete(args.key)
                invoke.resolve(okResponse())
            } catch (ex: IllegalArgumentException) {
                invoke.reject(ex.message ?: "Invalid secret key")
            } catch (ex: IllegalStateException) {
                invoke.reject(ex.message ?: "Android Keystore delete failed")
            } catch (_: Exception) {
                invoke.reject("Android Keystore delete failed")
            }
        }
    }

    @Command
    fun beginLogin(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(BeginLoginArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid beginLogin arguments")
            return
        }

        if (!isAllowedLoginStartUrl(args.url)) {
            invoke.reject("Rejected login start URL: only HTTPS music.youtube.com is allowed")
            return
        }

        activity.runOnUiThread {
            try {
                loginSheet.open(activity, args.url)
                invoke.resolve(okResponse())
            } catch (ex: IllegalArgumentException) {
                invoke.reject(ex.message ?: "Invalid login start URL")
            } catch (ex: IllegalStateException) {
                invoke.reject(ex.message ?: "Unable to open login sheet")
            } catch (_: Exception) {
                invoke.reject("Failed to open login sheet")
            }
        }
    }

    @Command
    fun extractLoginCookies(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                val extracted = loginSheet.extractCookies()
                val response = JSObject().apply {
                    put("musicCookies", cookiePairsToJsArray(extracted.musicCookies))
                    put("youtubeCookies", cookiePairsToJsArray(extracted.youtubeCookies))
                }
                invoke.resolve(response)
            } catch (_: Exception) {
                invoke.reject("Failed to extract login cookies")
            }
        }
    }

    @Command
    fun closeLogin(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(CloseLoginArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid closeLogin arguments")
            return
        }

        activity.runOnUiThread {
            try {
                loginSheet.close(args.clearCookies)
                invoke.resolve(okResponse())
            } catch (_: Exception) {
                invoke.reject("Failed to close login sheet")
            }
        }
    }

    @Command
    fun clearLoginData(invoke: Invoke) {
        activity.runOnUiThread {
            try {
                loginSheet.clearAllLoginData(appContext)
                invoke.resolve(okResponse())
            } catch (_: Exception) {
                invoke.reject("Failed to clear login data")
            }
        }
    }

    @Command
    fun exportFile(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(ExportFileArgs::class.java)
        } catch (_: Exception) {
            invoke.reject("Invalid exportFile arguments")
            return
        }

        if (!isValidExportSourcePath(args.sourcePath)) {
            invoke.reject("Rejected invalid export source path")
            return
        }
        if (sanitizeExportFilename(args.suggestedName) == null) {
            invoke.reject("Rejected invalid export filename")
            return
        }

        runOnIoThread(invoke) {
            try {
                val exported = KokisFileExporter.exportFile(
                    context = appContext,
                    sourcePath = args.sourcePath,
                    suggestedName = args.suggestedName,
                    mimeType = args.mimeType
                )
                val result = JSObject().apply {
                    put("exported", exported.exported)
                    if (exported.displayPath != null) {
                        put("displayPath", exported.displayPath)
                    } else {
                        put("displayPath", JSONObject.NULL)
                    }
                }
                invoke.resolve(result)
            } catch (ex: IllegalArgumentException) {
                invoke.reject(ex.message ?: "Invalid export arguments")
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "Failed to export file")
            }
        }
    }

    override fun onDestroy(activity: AppCompatActivity) {
        super.onDestroy(activity)
        mainHandler.post {
            loginSheet.close(clearCookies = false)
        }
        ioExecutor.shutdown()
    }

    private fun runOnIoThread(invoke: Invoke, block: () -> Unit) {
        try {
            ioExecutor.execute(block)
        } catch (_: RejectedExecutionException) {
            invoke.reject("Auth plugin has been shut down")
        }
    }

    private fun emitLoginReady() {
        // Security: NEVER include cookies or session data in the login-ready event.
        val payload = JSObject().apply {
            put("ready", true)
        }
        mainHandler.post {
            trigger(LOGIN_READY_EVENT, payload)
        }
    }

    private fun cookiePairsToJsArray(pairs: List<Pair<String, String>>): JSArray {
        val array = JSArray()
        for ((name, value) in pairs) {
            val item = JSObject().apply {
                put("name", name)
                put("value", value)
            }
            array.put(item)
        }
        return array
    }

    private fun okResponse(): JSObject = JSObject().apply {
        put("ok", true)
    }

    companion object {
        private const val LOGIN_READY_EVENT = "login-ready"
    }
}
