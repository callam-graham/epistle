package org.ruix.epistle

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.epistle_android.exchange
import uniffi.epistle_android.needsSync
import androidx.compose.ui.platform.LocalContext

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(colorScheme = darkColorScheme()) {
                Surface(Modifier.fillMaxSize()) { Messenger() }
            }
        }
    }
}

private fun command(op: String) = JSONObject().put("op", op)
private fun JSONObject.rows(key: String): List<JSONObject> {
    val array = getJSONArray(key)
    return List(array.length()) { array.getJSONObject(it) }
}

@Composable
private fun Messenger() {
    val directory = LocalContext.current.noBackupFilesDir.absolutePath
    var server by remember { mutableStateOf("http://127.0.0.1:8484") }
    var token by remember { mutableStateOf("") }
    var inbox by remember { mutableStateOf<JSONObject?>(null) }
    var selected by remember { mutableStateOf<Long?>(null) }
    var archived by remember { mutableStateOf(false) }
    var draft by remember(selected) { mutableStateOf("") }
    var error by remember { mutableStateOf("") }
    var pending by remember { mutableStateOf<JSONObject?>(null) }
    val ready = pending == null || (inbox != null && pending?.optString("op") == "sync")
    val chats = inbox?.rows("chats").orEmpty()
    val chat = chats.find { it.getLong("id") == selected }

    // Serialize requests so an old poll cannot overwrite a new send.
    LaunchedEffect(pending, inbox != null) {
        val action = pending ?: run {
            if (inbox != null) {
                do { delay(500) } while (!needsSync())
                pending = command("sync")
            }
            return@LaunchedEffect
        }
        val response = withContext(Dispatchers.IO) {
            JSONObject(exchange(server.trim(), token, directory, action.toString()))
        }
        error = response.optString("error")
        if (error == "Device unauthorized") {
            inbox = null
            selected = null
            token = ""
        }
        if (error.isEmpty()) {
            inbox = response
            when (action.getString("op")) {
                "create" -> selected = response.rows("chats").last().getLong("id")
                "send" -> draft = ""
                "archive", "delete_quick" -> selected = null
            }
        }
        pending = null
    }
    Column(Modifier.fillMaxSize().safeDrawingPadding().imePadding().padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(chat?.getString("title") ?: "Epistle", style = MaterialTheme.typography.headlineMedium)
        if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)
        inbox?.let { state ->
            val waiting = state.getInt("pending")
            val failed = state.getInt("failed")
            if (state.getBoolean("offline")) Text("Offline · showing saved messages")
            if (waiting + failed > 0) {
                TextButton({ pending = command("retry") }, enabled = ready) {
                    Text("$waiting pending · $failed failed · Retry")
                }
            }
        }
        if (inbox == null) {
            OutlinedTextField(server, { server = it }, label = { Text("Server URL") }, enabled = ready)
            OutlinedTextField(token, { token = it }, label = { Text("Device token") },
                visualTransformation = PasswordVisualTransformation(), enabled = ready)
            Button({ pending = command("sync") }, enabled = ready && token.isNotBlank()) { Text("Connect") }
        } else if (chat == null) {
            Row {
                Button({
                    pending = command("create").put("kind", "quick").put("title", "New question")
                }, enabled = ready) { Text("Quick chat") }
                TextButton({ archived = !archived }) { Text(if (archived) "Inbox" else "Archive") }
            }
            LazyColumn {
                items(chats.reversed().filter { it.getBoolean("archived") == archived }) { item ->
                    TextButton({ selected = item.getLong("id") }, enabled = ready) {
                        Text(item.getString("title"), Modifier.fillMaxWidth())
                    }
                }
            }
        } else {
            val id = chat.getLong("id")
            val saved = chat.getBoolean("archived")
            Row {
                TextButton({ selected = null }, enabled = ready) { Text("Back") }
                if (chat.getString("kind") == "quick") {
                    TextButton({
                        pending = command("archive").put("chat", id).put("archived", !saved)
                    }, enabled = ready) { Text(if (saved) "Restore" else "Archive") }
                    if (saved) TextButton({
                        pending = command("delete_quick").put("chat", id)
                    }, enabled = ready) { Text("Delete forever") }
                }
            }
            if (chat.getString("kind") == "quick") Text("Private · Wheatley is not connected")
            LazyColumn(Modifier.weight(1f), reverseLayout = true) {
                items(chat.rows("messages").reversed()) { message ->
                    Text(message.getString("author"), color = MaterialTheme.colorScheme.primary)
                    Text(message.getString("body").ifEmpty { "Message deleted" }, Modifier.padding(bottom = 14.dp))
                }
            }
            if (!saved) Row {
                OutlinedTextField(draft, { draft = it }, Modifier.weight(1f), enabled = ready,
                    placeholder = { Text("Message") })
                Button({ pending = command("send").put("chat", id).put("body", draft) },
                    enabled = ready && draft.isNotBlank()) { Text("Send") }
            }
        }
    }
}
