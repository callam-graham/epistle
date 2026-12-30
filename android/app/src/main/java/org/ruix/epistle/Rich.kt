package org.ruix.epistle

import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.graphics.drawable.Drawable
import android.net.Uri
import android.widget.ImageView
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import java.nio.ByteBuffer
import kotlinx.coroutines.*
import uniffi.epistle_android.*

@Composable
internal fun Transfer(chat: ThreadView, uri: Uri, close: () -> Unit, sent: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val id = remember { java.util.UUID.randomUUID().toString() }
    var data by remember { mutableStateOf<ByteArray?>(null) }
    var offset by remember { mutableIntStateOf(0) }
    var running by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = { if (!running) close() },
        title = { Text("Send image to " + chat.title + "?") },
        text = {
            Column {
                Text("JPEG, PNG or GIF · up to 10 MiB. The original may contain location data.")
                if (error.isNotEmpty()) Text(error)
                if (running) {
                    val fraction = offset.toFloat() / (data?.size ?: 1)
                    LinearProgressIndicator(progress = { fraction })
                    Text("Sending ${(fraction * 100).toInt()}%")
                }
            }
        },
        dismissButton = { TextButton(close, enabled = !running) { Text("Cancel") } },
        confirmButton = {
            Button(onClick = {
                running = true
                error = ""
                scope.launch {
                    try {
                        val bytes = data ?: withContext(Dispatchers.IO) {
                            require(uri.scheme == "content")
                            val max = 10 * 1024 * 1024
                            ctx.contentResolver.openInputStream(uri)!!.use { input ->
                                val out = java.io.ByteArrayOutputStream()
                                val buffer = ByteArray(65536)
                                while (true) {
                                    val n = input.read(buffer)
                                    if (n < 0) break
                                    require(out.size() + n <= max)
                                    out.write(buffer, 0, n)
                                }
                                require(out.size() > 0)
                                out.toByteArray()
                            }
                        }
                        data = bytes
                        while (offset < bytes.size) {
                            val end = minOf(bytes.size, offset + 262144)
                            offset = withContext(Dispatchers.IO) {
                                Account.upload(ctx, chat.id, id, offset, bytes.size, bytes.copyOfRange(offset, end))
                            }
                        }
                        sent()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        error = (e as? MobileException.Failure)?.reason ?: "Cannot read image. Check size and permissions."
                    } finally {
                        running = false
                    }
                }
            }, enabled = !running) { Text(if (error.isEmpty()) "Send" else "Retry") }
        },
    )
}

@Composable
internal fun Attachment(chat: ULong, line: Line) {
    val ctx = LocalContext.current
    var original by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    var failed by remember { mutableStateOf(false) }
    var drawable by remember { mutableStateOf<Drawable?>(null) }
    var playing by remember { mutableStateOf(false) }
    LaunchedEffect(chat, line.id, original, attempt) {
        failed = false
        try {
            drawable = withContext(Dispatchers.IO) {
                val bytes = Account.media(ctx, chat, line.id, original)
                ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
                    val size = maxOf(info.size.width, info.size.height)
                    if (size > 1600) decoder.setTargetSampleSize((size + 1599) / 1600)
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            failed = true
        }
    }
    val animation = drawable as? AnimatedImageDrawable
    DisposableEffect(animation, playing) {
        if (playing) animation?.start()
        onDispose { animation?.stop() }
    }
    drawable?.let { picture ->
        AndroidView(
            factory = { ImageView(it).apply { adjustViewBounds = true } },
            update = { it.setImageDrawable(picture); it.contentDescription = line.body + " from " + line.author },
            modifier = Modifier.fillMaxWidth().heightIn(max = if (original) 400.dp else 180.dp),
        )
    }
    if (failed) TextButton({ attempt++ }) { Text("Retry image") }
    else if (drawable == null) Text("Loading preview…")
    else Row {
        TextButton({ playing = false; original = !original }) { Text(if (original) "Thumbnail" else "Open image") }
        if (animation != null) TextButton({ playing = !playing }) { Text(if (playing) "Stop GIF" else "Play GIF") }
    }
}

@Composable
internal fun MessageOptions(chat: ThreadView, line: Line, mine: Boolean, close: () -> Unit, submit: (Action) -> Unit) {
    var body by remember { mutableStateOf(line.body) }
    var deleting by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = close,
        title = { Text(if (deleting) "Delete this message?" else "Message actions") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                if (!deleting) {
                    Text("React · tap again to remove")
                    Row {
                        listOf("👍","❤️","😂","🎉","👀").forEach { emoji ->
                            TextButton({ submit(Action.React(chat.id, line.id, emoji)) }, Modifier.weight(1f), contentPadding = PaddingValues(0.dp)) { Text(emoji) }
                        }
                    }
                    if (mine && line.mime == null) {
                        OutlinedTextField(body, { body = it }, label = { Text("Edit message") })
                        TextButton({ submit(Action.Edit(chat.id, line.id, body)) }, enabled = body.isNotBlank() && body != line.body) { Text("Save edit") }
                    }
                    if (mine || chat.manage) TextButton({ deleting = true }) { Text("Delete…") }
                } else Text("This removes the message for everyone.")
            }
        },
        confirmButton = { if (deleting) TextButton({ submit(Action.DeleteMessage(chat.id, line.id)) }) { Text("Delete") } },
        dismissButton = { TextButton(close) { Text("Close") } },
    )
}
