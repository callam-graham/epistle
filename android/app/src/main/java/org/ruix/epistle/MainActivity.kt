package org.ruix.epistle

import android.Manifest
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import java.util.concurrent.Executors
import kotlinx.coroutines.*
import org.unifiedpush.android.connector.UnifiedPush
import uniffi.epistle_android.*

private val io = Executors.newSingleThreadExecutor().asCoroutineDispatcher()
private val background = CoroutineScope(io + SupervisorJob())
private val mint = Color(0xff65deca)
private val muted = Color(0xffadbed0)

class MainActivity : ComponentActivity() {
    private val permission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {}
    private var running by mutableStateOf(false)

    override fun onStart() {
        super.onStart()
        background.launch { Account.foreground(true) }
        running = true
    }

    override fun onStop() {
        running = false
        background.launch { Account.foreground(false) }
        super.onStop()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme(
                colorScheme =
                    darkColorScheme(
                        primary = mint,
                        surface = Color(0xff162330),
                        background = Color(0xff101924),
                        onPrimary = Color(0xff102121),
                    )
            ) {
                Surface(Modifier.fillMaxSize()) { Messenger() }
            }
        }
    }

    @Composable
    private fun Messenger() {
        val ctx = applicationContext
        var server by rememberSaveable { mutableStateOf("http://127.0.0.1:8484") }
        var code by remember { mutableStateOf("") }
        var paired by remember { mutableStateOf(settings().contains("credential")) }
        var inbox by remember { mutableStateOf<Snapshot?>(null) }
        var selected by rememberSaveable {
            mutableLongStateOf(if (intent.action == android.content.Intent.ACTION_SEND) 0L else intent.data?.lastPathSegment?.toLongOrNull() ?: 0L)
        }
        var query by rememberSaveable { mutableStateOf("") }
        var options by remember(selected) { mutableStateOf<ULong?>(null) }
        @Suppress("DEPRECATION")
        var attachment by rememberSaveable {
            mutableStateOf(if (intent.action == android.content.Intent.ACTION_SEND)
                intent.getParcelableExtra<android.net.Uri>(android.content.Intent.EXTRA_STREAM)?.takeIf { it.scheme == "content" }
                else null)
        }
        val picker = androidx.activity.compose.rememberLauncherForActivityResult(
            ActivityResultContracts.PickVisualMedia()
        ) { attachment = it }
        var archived by rememberSaveable { mutableStateOf(false) }
        var error by remember { mutableStateOf("") }
        var busy by remember { mutableStateOf(false) }
        var dialog by rememberSaveable { mutableStateOf("") }
        val scope = rememberCoroutineScope()
        val chat = inbox?.chats?.find { it.id.toLong() == selected }
        val timeline = remember(selected) { LazyListState() }
        val latest by remember(timeline) { derivedStateOf { !timeline.canScrollBackward } }
        var draft by remember(selected) { mutableStateOf(Draft("", 0u)) }
        var loaded by remember(selected) { mutableStateOf(false) }

        fun save(value: Draft) {
            draft = value
            val id = selected.toULong()
            background.launch {
                runCatching { Account.save(ctx, id, value) }
                    .onFailure {
                        withContext(Dispatchers.Main) { error = "Draft could not be saved" }
                    }
            }
        }
        fun submit(action: Action) {
            if (busy) return
            busy = true
            val old = draft
            scope.launch {
                try {
                    val state = withContext(io) { Account.run(ctx, action) }
                    val stayAtEnd = latest && query.isBlank()
                    val previous = chat?.messages?.lastOrNull()?.id
                    inbox = state
                    if (stayAtEnd && previous != state.chats.find { it.id.toLong() == selected }?.messages?.lastOrNull()?.id) {
                        timeline.requestScrollToItem(0)
                    }
                    if (action !is Action.Sync) {
                        dialog = ""
                        error = ""
                    }
                    if (state.created != null) {
                        archived = false
                        selected = state.created!!.toLong()
                    }
                    when (action) {
                        is Action.Accept -> selected = action.chat.toLong()
                        is Action.Archive,
                        is Action.Delete -> selected = 0L
                        is Action.Send ->
                            if (selected == action.chat.toLong() && draft == old) {
                                save(Draft("", 0u))
                                timeline.scrollToItem(0)
                            }
                        else -> Unit
                    }
                    if (state.offline && state.pending > 0uL) wake(ctx)
                    if (state.chats.none { it.id.toLong() == selected }) selected = 0L
                } catch (e: Exception) {
                    if (e is CancellationException) throw e
                    error = (e as? MobileException.Failure)?.reason ?: "Unable to load your account"
                    if (!settings().contains("credential")) {
                        paired = false
                        inbox = null
                        selected = 0L
                    }
                } finally {
                    busy = false
                }
            }
        }
        LaunchedEffect(chat?.id) {
            if (chat != null) {
                draft = withContext(io) { Account.draft(ctx, chat.id) }
                loaded = true
            }
        }
        LaunchedEffect(running, paired, selected, latest, dialog, query) {
            Account.viewing =
                if (running && paired && query.isBlank() && latest && dialog.isEmpty() && selected != 0L)
                    selected.toULong()
                else null
        }
        LaunchedEffect(running, paired) {
            if (!paired || !running) return@LaunchedEffect
            if (Build.VERSION.SDK_INT >= 33 && !settings().getBoolean("asked", false)) {
                settings().edit().putBoolean("asked", true).apply()
                permission.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
            if (settings().getBoolean("enabled", false)) UnifiedPush.register(ctx)
            if (!busy) submit(Action.Sync)
            while (isActive) {
                delay(700)
                if (busy) continue
                val current = inbox?.chats?.find { it.id.toLong() == selected }
                if (
                    current != null &&
                        Account.viewing == current.id &&
                        current.unread > 0uL &&
                        inbox?.offline == false
                ) {
                    submit(Action.Read(current.id, current.messages.last().id))
                } else if (
                    withContext(io) { runCatching { Account.needsSync(ctx) }.getOrDefault(false) }
                ) {
                    submit(Action.Sync)
                }
            }
        }
        BackHandler(selected != 0L || archived) {
            if (selected != 0L) selected = 0L else archived = false
        }
        Column(
            Modifier.fillMaxSize().safeDrawingPadding().imePadding().padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(9.dp),
        ) {
            if (!paired) {
                Column(
                    Modifier.verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    Text("Epistle", style = MaterialTheme.typography.displaySmall, color = mint)
                    Text("Pair this phone", style = MaterialTheme.typography.headlineSmall)
                    OutlinedTextField(
                        server,
                        { server = it },
                        Modifier.fillMaxWidth(),
                        singleLine = true,
                        label = { Text("Server URL") },
                    )
                    OutlinedTextField(
                        code,
                        { code = it },
                        Modifier.fillMaxWidth(),
                        singleLine = true,
                        label = { Text("One-time pairing code") },
                        visualTransformation = PasswordVisualTransformation(),
                    )
                    Button(
                        {
                            busy = true
                            scope.launch {
                                try {
                                    withContext(io) {
                                        Account.connect(ctx, server.trim(), code.trim())
                                    }
                                    code = ""
                                    error = ""
                                    paired = true
                                } catch (e: Exception) {
                                    error = "Check the server address and use a fresh pairing code."
                                } finally {
                                    busy = false
                                }
                            }
                        },
                        Modifier.fillMaxWidth(),
                        enabled = !busy && code.isNotBlank(),
                    ) {
                        Text(if (busy) "Connecting…" else "Pair device")
                    }
                    Text(
                        "Generate a five-minute code with epistlectl on your server.",
                        color = muted,
                    )
                    if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)
                }
                return@Column
            }
            if (error.isNotEmpty())
                Text(
                    error,
                    Modifier.clickable { error = "" },
                    color = MaterialTheme.colorScheme.error,
                )
            inbox?.let {
                if (it.offline) Text("Offline · showing saved messages", color = Color(0xffffbf85))
                if (it.pending + it.failed > 0uL)
                    TextButton({ submit(Action.Retry) }) {
                        Text("${it.pending} pending · ${it.failed} failed · Retry")
                    }
            }
            if (chat == null) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        if (archived) "Archive" else "Epistle",
                        Modifier.weight(1f),
                        style = MaterialTheme.typography.headlineMedium,
                        color = mint,
                    )
                    TextButton({ submit(Action.Sync) }, enabled = !busy) { Text("Refresh") }
                    TextButton({ dialog = "Notifications" }) { Text("Alerts") }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Button({ dialog = "New conversation" }) { Text("New") }
                    OutlinedButton({ submit(Action.Quick) }, enabled = !busy) { Text("Quick chat") }
                    TextButton({ archived = !archived }) {
                        Text(if (archived) "Inbox" else "Archive")
                    }
                }
                if (!archived) TextButton({ submit(Action.Assistant) }, enabled = !busy) {
                    Text("Wheatley · Ongoing chat")
                }
                if (attachment != null) TextButton({ attachment = null }) { Text("Choose a chat for this image · Cancel") }
                OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Search chats and messages") })
                inbox?.invitations?.forEach { (id, title) ->
                    OutlinedButton({ submit(Action.Accept(id)) }) { Text("Join $title") }
                }
                LazyColumn(Modifier.weight(1f)) {
                    items(
                        inbox?.chats.orEmpty().filter { room ->
                            room.archived == archived && (room.title.contains(query, true) || room.messages.any { it.body.contains(query, true) })
                        },
                        key = { it.id.toLong() },
                    ) { item ->
                        Row(
                            Modifier.fillMaxWidth()
                                .clickable {
                                    selected = item.id.toLong()
                                }
                                .padding(vertical = 13.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(
                                    if (item.quick) "Quick chat" else item.category,
                                    color = mint,
                                    style = MaterialTheme.typography.labelMedium,
                                )
                                Text(
                                    item.title,
                                    style = MaterialTheme.typography.titleMedium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Text(
                                    item.messages.lastOrNull { query.isBlank() || it.body.contains(query, true) }?.body?.ifEmpty { "Message deleted" }
                                        ?: "No messages yet",
                                    color = muted,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            if (item.unread > 0uL) Badge { Text(item.unread.toString()) }
                        }
                        HorizontalDivider()
                    }
                }
                Text(inbox?.user ?: "Connecting…", color = muted)
            } else {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    TextButton({ selected = 0L }) { Text("‹ Back") }
                    Text(
                        chat.title,
                        Modifier.weight(1f),
                        style = MaterialTheme.typography.titleMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (chat.manage) TextButton({ dialog = "Manage room" }) { Text("Members") }
                    if (chat.quick)
                        TextButton({ submit(Action.Archive(chat.id, !chat.archived)) }) {
                            Text(if (chat.archived) "Restore" else "Archive")
                        }
                }
                val status = if (chat.simulated) "Simulation · /help" else "Disconnected"
                if (chat.assistant) Text("Private · Wheatley · $status", color = muted)
                if (chat.quick) {
                    val date = chat.expires?.let {
                        java.time.format.DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm 'UTC'")
                            .withZone(java.time.ZoneOffset.UTC)
                            .format(java.time.Instant.ofEpochSecond(it.toLong()))
                    }
                    TextButton({ submit(Action.Expiry(chat.id, date == null)) }, enabled = !busy) {
                        Text(if (date == null) "Auto-delete in 7 days" else "Deletes $date · Keep")
                    }
                }
                if (chat.category == "Room") {
                    if (chat.owner == inbox?.user) {
                        var choosing by remember(chat.id) { mutableStateOf(false) }
                        Box {
                            TextButton({ choosing = true }, enabled = !busy) { Text("Wheatley · ${chat.mode} ▾") }
                            DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                                listOf("Off", "Mentions", "Conversational", "Proactive").forEachIndexed { index, name ->
                                    DropdownMenuItem(text = { Text(name) }, onClick = {
                                        choosing = false
                                        submit(Action.Wheatley(chat.id, index.toUByte()))
                                    })
                                }
                            }
                        }
                    }
                    if (chat.mode != "Off") Text("@Wheatley · ${chat.mode} · $status", color = muted)
                }
                if (chat.archived) TextButton({ dialog = "Delete forever?" }) { Text("Delete") }
                if (query.isNotBlank()) TextButton({ query = "" }) { Text("Showing matches for “$query” · Clear") }
                LazyColumn(
                    Modifier.weight(1f),
                    state = timeline,
                    reverseLayout = true,
                    verticalArrangement = Arrangement.spacedBy(9.dp),
                ) {
                    items(chat.messages.asReversed().filter { query.isBlank() || chat.title.contains(query, true) || it.body.contains(query,true) }, key = { it.id.toLong() }) { line ->
                        val mine = line.author == inbox?.user
                        fun reply() {
                            if (loaded && !chat.archived && line.body.isNotEmpty())
                                save(Draft(draft.body, line.id))
                        }
                        Row(
                            Modifier.fillMaxWidth().pointerInput(line.id, loaded, chat.archived) {
                                var drag = 0f
                                detectHorizontalDragGestures(
                                    onDragStart = { drag = 0f },
                                    onDragEnd = { if (drag > 60.dp.toPx()) reply() },
                                ) { _, delta ->
                                    drag += delta
                                }
                            },
                            horizontalArrangement = if (mine) Arrangement.End else Arrangement.Start,
                        ) {
                            Surface(
                                shape = MaterialTheme.shapes.medium,
                                color = if (mine) Color(0xff204243) else Color(0xff243849),
                                modifier = Modifier.fillMaxWidth(.9f),
                            ) {
                                Column(Modifier.padding(12.dp)) {
                                    Row {
                                        Text(line.author, Modifier.weight(1f), color = mint)
                                        if (!chat.archived && line.body.isNotEmpty())
                                            Text("Actions", Modifier.clickable { options = line.id }.padding(horizontal = 6.dp), color = mint)
                                        if (!chat.archived && line.body.isNotEmpty())
                                            Text(
                                                "Reply",
                                                Modifier.clickable { reply() },
                                                color = muted,
                                            )
                                    }
                                    line.quote?.let { Text("↖ $it", color = muted, maxLines = 2) }
                                    if (line.mime != null) Attachment(chat.id, line)
                                    else Text(line.body.ifEmpty { "Message deleted" })
                                    if (line.edited) Text("Edited", color = muted)
                                    if (line.reactions.isNotEmpty()) Text(line.reactions.entries.joinToString("  ") { "${it.value} ${it.key}" })
                                    if (line.readers.isNotEmpty())
                                        Text(
                                            "Read by " + line.readers.joinToString(),
                                            style = MaterialTheme.typography.labelSmall,
                                            color = muted,
                                        )
                                }
                            }
                        }
                    }
                }
                if (!chat.archived) {
                    if (draft.reply != 0uL)
                        Text(
                            "Replying to " +
                                chat.messages
                                    .find { it.id == draft.reply }
                                    ?.body
                                    .orEmpty()
                                    .take(40) +
                                " · Cancel",
                            Modifier.clickable { save(Draft(draft.body, 0u)) },
                            color = mint,
                        )
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        TextButton({
                            picker.launch(androidx.activity.result.PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                        }, enabled = !busy) { Text("Photo") }
                        OutlinedTextField(
                            draft.body,
                            { save(Draft(it, draft.reply)) },
                            Modifier.weight(1f),
                            enabled = loaded,
                            maxLines = 4,
                            placeholder = { Text("Message") },
                        )
                        Button(
                            { submit(Action.Send(chat.id, draft.body, draft.reply)) },
                            enabled = !busy && draft.body.isNotBlank(),
                        ) {
                            Text("Send")
                        }
                    }
                }
            }
        }
        if (chat != null && !chat.archived) {
            attachment?.let { uri ->
                key(chat.id, uri) {
                    Transfer(chat, uri, { attachment = null }) { attachment = null; query = ""; submit(Action.Sync) }
                }
            }
            chat.messages.find { it.id == options && it.body.isNotEmpty() }?.let { line ->
                MessageOptions(chat, line, line.author == inbox?.user, { options = null }) {
                    if (!busy) { options = null; submit(it) }
                }
            }
        }
        if (dialog.isNotEmpty()) Options(dialog, inbox, chat, { dialog = "" }, ::submit)
    }
}

@Composable
private fun Options(
    title: String,
    state: Snapshot?,
    chat: ThreadView?,
    close: () -> Unit,
    submit: (Action) -> Unit,
) {
    val context = androidx.compose.ui.platform.LocalContext.current
    var name by remember { mutableStateOf("") }
    var users by remember { mutableStateOf("") }
    var kind by remember { mutableStateOf("Room") }
    var flag by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(title) },
        dismissButton = { TextButton(close) { Text("Close") } },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                when (title) {
                    "Notifications" -> {
                        Text("UnifiedPush · " + context.settings().getString("push", "Off"))
                        Text(
                            "Choose your self-hosted distributor for background delivery. Without one, open Epistle and tap Refresh."
                        )
                        UnifiedPush.getDistributors(context).forEach { pkg ->
                            Button({
                                context.settings().edit().putBoolean("enabled", true).apply()
                                UnifiedPush.saveDistributor(context, pkg)
                                UnifiedPush.register(context)
                                close()
                            }) {
                                Text(pkg)
                            }
                        }
                        TextButton({
                            context
                                .settings()
                                .edit()
                                .putBoolean("enabled", false)
                                .putString("endpoint", "")
                                .putString("push", "Off")
                                .apply()
                            UnifiedPush.unregister(context)
                            wake(context)
                            close()
                        }) {
                            Text("Disable background push")
                        }
                        TextButton({
                            context.startActivity(
                                android.content
                                    .Intent(
                                        android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS
                                    )
                                    .putExtra(
                                        android.provider.Settings.EXTRA_APP_PACKAGE,
                                        context.packageName,
                                    )
                            )
                        }) {
                            Text("Android notification settings")
                        }
                    }
                    "New conversation" -> {
                        Row {
                            listOf("Room", "Direct", "Group").forEach { item ->
                                TextButton({ kind = item }) {
                                    Text(item, color = if (kind == item) mint else muted)
                                }
                            }
                        }
                        if (kind != "Direct")
                            OutlinedTextField(name, { name = it }, label = { Text("Name") })
                        if (kind != "Room")
                            OutlinedTextField(
                                users,
                                { users = it },
                                label = {
                                    Text(
                                        if (kind == "Direct") "Username"
                                        else "Users, comma separated"
                                    )
                                },
                            )
                        else
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Checkbox(flag, { flag = it })
                                Text("Public room")
                            }
                    }
                    "Manage room" ->
                        if (chat != null) {
                            OutlinedTextField(
                                users,
                                { users = it },
                                label = { Text("Invite username") },
                            )
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Checkbox(flag, { flag = it })
                                Text("Include earlier history")
                            }
                            chat.members
                                .filter { it != state?.user && it != chat.owner }
                                .forEach { user ->
                                    Text(user)
                                    Row {
                                        if (chat.owner == state?.user)
                                            TextButton({
                                                submit(
                                                    Action.Moderator(
                                                        chat.id,
                                                        user,
                                                        user !in chat.moderators,
                                                    )
                                                )
                                            }) {
                                                Text(
                                                    if (user in chat.moderators) "Demote"
                                                    else "Promote"
                                                )
                                            }
                                        if (chat.owner == state?.user || user !in chat.moderators)
                                            TextButton({ submit(Action.Remove(chat.id, user)) }) {
                                                Text("Remove")
                                            }
                                    }
                                }
                        }
                    else -> Text("This removes the archived session from all devices.")
                }
            }
        },
        confirmButton = {
            when (title) {
                "New conversation" ->
                    Button({
                        submit(
                            when (kind) {
                                "Room" -> Action.Room(name, flag)
                                "Group" ->
                                    Action.Group(
                                        name,
                                        users
                                            .split(",")
                                            .map { it.trim() }
                                            .filter { it.isNotEmpty() },
                                    )
                                else -> Action.Direct(users.trim())
                            }
                        )
                    }) {
                        Text("Create")
                    }
                "Manage room" ->
                    if (chat != null)
                        Button(
                            { submit(Action.Invite(chat.id, users.trim(), flag)) },
                            enabled = users.isNotBlank(),
                        ) {
                            Text("Invite")
                        }
                "Delete forever?" ->
                    if (chat != null)
                        Button({ submit(Action.Delete(chat.id)) }) { Text("Delete forever") }
            }
        },
    )
}
