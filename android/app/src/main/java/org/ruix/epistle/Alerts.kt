package org.ruix.epistle

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.Person
import androidx.core.app.RemoteInput
import androidx.work.*
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage
import uniffi.epistle_android.*

private const val channel = "messages"

internal object Alerts {
    fun clear(ctx: Context) = ctx.getSystemService(NotificationManager::class.java).cancelAll()

    fun update(ctx: Context, state: Snapshot, viewing: ULong?) {
        val manager = ctx.getSystemService(NotificationManager::class.java)
        if (!manager.areNotificationsEnabled()) return
        manager.createNotificationChannel(
            NotificationChannel(channel, "Messages", NotificationManager.IMPORTANCE_HIGH)
        )
        val prefs = ctx.settings()
        val active = mutableSetOf<String>()
        for (chat in state.chats) {
            if (chat.assistant || chat.archived || chat.unread == 0uL || chat.id == viewing) continue
            val last =
                chat.messages.lastOrNull { it.author != "Wheatley" && it.author != state.user && it.body.isNotEmpty() }
                    ?: continue
            val tag = "chat-${chat.id}"
            active.add(tag)
            if (prefs.getLong(tag, 0) >= last.id.toLong()) continue
            val style =
                NotificationCompat.MessagingStyle(Person.Builder().setName(state.user).build())
                    .setGroupConversation(chat.category != "Direct")
            if (chat.category != "Direct") style.setConversationTitle(chat.title)
            style.addMessage(
                last.body.take(1000),
                last.time.toLong() * 1000,
                Person.Builder().setName(last.author).build(),
            )
            fun intent(action: String) =
                Intent(ctx, MessageAction::class.java)
                    .setAction(action)
                    .setData(Uri.parse("epistle://action/${chat.id}/${last.id}"))
            val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            val reply =
                PendingIntent.getBroadcast(
                    ctx,
                    0,
                    intent("reply"),
                    PendingIntent.FLAG_UPDATE_CURRENT or mutable,
                )
            val read =
                PendingIntent.getBroadcast(ctx, 0, intent("read"), PendingIntent.FLAG_IMMUTABLE)
            val open =
                PendingIntent.getActivity(
                    ctx,
                    0,
                    Intent(ctx, MainActivity::class.java)
                        .setData(Uri.parse("epistle://open/${chat.id}"))
                        .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP),
                    PendingIntent.FLAG_IMMUTABLE,
                )
            val notice =
                NotificationCompat.Builder(ctx, channel)
                    .setSmallIcon(R.drawable.ic_mail)
                    .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                    .setPublicVersion(
                        NotificationCompat.Builder(ctx, channel)
                            .setSmallIcon(R.drawable.ic_mail)
                            .setContentTitle("Epistle")
                            .setContentText("New message")
                            .build()
                    )
                    .setStyle(style)
                    .setCategory(NotificationCompat.CATEGORY_MESSAGE)
                    .setContentIntent(open)
                    .setAutoCancel(true)
                    .addAction(
                        NotificationCompat.Action.Builder(R.drawable.ic_mail, "Reply", reply)
                            .setSemanticAction(NotificationCompat.Action.SEMANTIC_ACTION_REPLY)
                            .setShowsUserInterface(false)
                            .setAllowGeneratedReplies(true)
                            .addRemoteInput(RemoteInput.Builder("text").setLabel("Reply").build())
                            .build()
                    )
                    .addAction(
                        NotificationCompat.Action.Builder(R.drawable.ic_mail, "Mark read", read)
                            .setSemanticAction(
                                NotificationCompat.Action.SEMANTIC_ACTION_MARK_AS_READ
                            )
                            .setShowsUserInterface(false)
                            .build()
                    )
                    .build()
            manager.notify(tag, 1, notice)
            prefs.edit().putLong(tag, last.id.toLong()).apply()
        }
        for (n in manager.activeNotifications) {
            val tag = n.tag ?: continue
            if (tag.startsWith("chat-") && tag !in active) manager.cancel(tag, 1)
        }
    }
}

class MessageAction : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val ids = intent.data?.pathSegments ?: return
        val chat = ids.getOrNull(0)?.toULongOrNull() ?: return
        val through = ids.getOrNull(1)?.toULongOrNull() ?: return
        val body = RemoteInput.getResultsFromIntent(intent)?.getCharSequence("text")?.toString()
        if (intent.action == "reply" && body.isNullOrBlank()) return
        val pending = goAsync()
        Thread {
                try {
                    Account.notification(
                        context,
                        chat,
                        through,
                        if (intent.action == "reply") body else null,
                    )
                    wake(context)
                    context
                        .getSystemService(NotificationManager::class.java)
                        .cancel("chat-$chat", 1)
                } catch (_: Exception) {
                    android.util.Log.w("Epistle", "Could not queue notification action")
                } finally {
                    pending.finish()
                }
            }
            .start()
    }
}

internal fun wake(ctx: Context) {
    val request =
        OneTimeWorkRequestBuilder<SyncWorker>()
            .apply {
                if (Build.VERSION.SDK_INT >= 31)
                    setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
            }
            .build()
    WorkManager.getInstance(ctx)
        .enqueueUniqueWork("sync", ExistingWorkPolicy.APPEND_OR_REPLACE, request)
}

class SyncWorker(ctx: Context, params: WorkerParameters) : Worker(ctx, params) {
    override fun doWork(): Result {
        val ctx = applicationContext
        val prefs = ctx.settings()
        if (!prefs.contains("credential")) return Result.success()
        return try {
            val state = Account.run(ctx, Action.Sync)
            if (state.offline) return if (runAttemptCount < 6) Result.retry() else Result.failure()
            prefs.getString("endpoint", null)?.let {
                Account.register(ctx, it)
                prefs
                    .edit()
                    .remove("endpoint")
                    .putString("push", if (it.isEmpty()) "Off" else "Connected")
                    .apply()
            }
            Result.success()
        } catch (e: Exception) {
            if (prefs.contains("endpoint"))
                prefs.edit().putString("push", "Registration failed · check server").apply()
            if (runAttemptCount < 6) Result.retry() else Result.failure()
        }
    }
}

class WakeService : PushService() {
    override fun onMessage(message: PushMessage, instance: String) = wake(this)

    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        if (!settings().getBoolean("enabled", false)) return
        settings()
            .edit()
            .putString("endpoint", endpoint.url)
            .putString("push", "Registering")
            .apply()
        wake(this)
    }

    override fun onUnregistered(instance: String) {
        settings().edit().putString("endpoint", "").putString("push", "Off").apply()
        wake(this)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) {
        settings().edit().putString("push", "Registration failed").apply()
    }
}
