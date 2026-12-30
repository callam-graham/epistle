package org.ruix.epistle

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import uniffi.epistle_android.*

internal fun Context.settings() = getSharedPreferences("account", Context.MODE_PRIVATE)

// Only the wrapped device credential goes to disk. No key material leaves Android Keystore.
private object Vault {
    private const val alias = "epistle.device"

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let {
            return it
        }
        val spec =
            KeyGenParameterSpec.Builder(
                    alias,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build()
        return KeyGenerator.getInstance("AES", "AndroidKeyStore").apply { init(spec) }.generateKey()
    }

    fun wrap(value: String): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        return Base64.encodeToString(
            cipher.iv + cipher.doFinal(value.toByteArray()),
            Base64.NO_WRAP,
        )
    }

    fun unwrap(value: String): String {
        val bytes = Base64.decode(value, Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, 12))
        return String(cipher.doFinal(bytes, 12, bytes.size - 12))
    }
}

// One redb handle per process. All operations run on worker threads.
internal object Account {
    private var client: Mobile? = null
    private var live = false
    @Volatile var viewing: ULong? = null

    @Synchronized
    fun connect(ctx: Context, server: String, code: String) {
        val token = pair(server, code)
        check(
            ctx.settings()
                .edit()
                .clear()
                .putString("url", server)
                .putString("credential", Vault.wrap(token))
                .commit()
        )
        close()
    }

    @Synchronized
    fun close() {
        client?.destroy()
        client = null
        viewing = null
    }

    @Synchronized
    fun foreground(on: Boolean) {
        if (live != on) close()
        live = on
    }

    private fun mobile(ctx: Context): Mobile {
        val prefs = ctx.settings()
        return client
            ?: Mobile(
                    prefs.getString("url", null)!!,
                    Vault.unwrap(prefs.getString("credential", null)!!),
                    ctx.noBackupFilesDir.absolutePath,
                    live,
                )
                .also { client = it }
    }

    @Synchronized fun upload(ctx: Context, chat: ULong, id: String, offset: Int, total: Int, bytes: ByteArray) =
        mobile(ctx).upload(chat, id, offset.toUInt(), total.toUInt(), bytes).toInt()

    @Synchronized fun media(ctx: Context, chat: ULong, message: ULong, original: Boolean) =
        mobile(ctx).media(chat, message, original)

    @Synchronized fun needsSync(ctx: Context) = mobile(ctx).needsSync()

    @Synchronized
    fun save(ctx: Context, chat: ULong, draft: Draft) = mobile(ctx).saveDraft(chat, draft)

    @Synchronized fun draft(ctx: Context, chat: ULong) = mobile(ctx).draft(chat)

    @Synchronized
    fun notification(ctx: Context, chat: ULong, through: ULong, reply: String?) =
        mobile(ctx).notification(chat, through, reply)

    @Synchronized fun register(ctx: Context, endpoint: String) = mobile(ctx).registerPush(endpoint)

    @Synchronized
    fun run(ctx: Context, action: Action): Snapshot {
        try {
            val state = mobile(ctx).execute(action)
            if (!state.offline) Alerts.update(ctx, state, viewing)
            return state
        } catch (e: MobileException.Failure) {
            if (e.reason == "Device unauthorized") {
                close()
                ctx.settings().edit().clear().commit()
                Alerts.clear(ctx)
            }
            throw e
        }
    }
}
