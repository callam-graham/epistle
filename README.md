<img src="assets/icon.svg" width="64" height="64" alt="">

# Epistle

A private messenger for a ruix homelab. Epistle runs one Rust server with an Iced desktop app and a Kotlin/Compose Android app sharing a Rust client through UniFFI.

**Early development.** Try it with disposable data. Both clients support human messaging and a [local Wheatley simulation](#wheatley-preview). No live model receives your messages.

## Run locally

Use Linux, stable Rust and the native build prerequisites for Iced and SurrealDB (including a C toolchain and pkg-config). The first build is memory intensive. From the project root, generate a pair of disposable device credentials in a fresh directory.

```sh
cargo build --locked -p epistle-server -p epistle-desktop
umask 077
mkdir data && python3 - <<'PY'
import json, pathlib, secrets
devices = {}
for user in ["alice", "bob"]:
    token = secrets.token_hex(32)
    pathlib.Path("data", user).write_text(token)
    devices[token] = user
pathlib.Path("data/devices.json").write_text(json.dumps(devices))
PY
target/debug/epistle-server --data data --devices data/devices.json --listen 127.0.0.1:8484
```

In two more terminals, run one client each.

```sh
EPISTLE_TOKEN_FILE=data/alice target/debug/epistle-desktop
EPISTLE_TOKEN_FILE=data/bob target/debug/epistle-desktop
```

Set EPISTLE_SERVER to change the base URL. Multiple tokens can map to one username. Keep the bootstrap token map private. Every device can see General. Server messages, local caches and client token files are plaintext at rest.

For ruix, run unprivileged in a native container with a private state directory and a separate file for credentials. Use `--listen unix:/run/epistle/http.sock` with a writable runtime directory behind ruix-proxy. Expose only the proxy to WireGuard peers. Keep plain TCP on loopback. Packaging and the Steel service belong in the ruix channel.

## Images and message actions

Use **Actions** on a message to react, edit your own text or delete a message you control. Each person can leave one reaction. Selecting it again removes it. Desktop shows reaction names for compatibility with fonts missing emoji. Quotes use the current message text or a deletion marker. Search scans locally synced titles and messages in the current inbox or archive. Access changes take effect at the next successful sync.

- **Linux** — Drop an image into an open conversation or choose **Paste image** (Ctrl Shift V). Clipboard images require `wl-paste` from wl-clipboard or `xclip` on PATH. Confirm the destination with **Send image** or F8. Use **Preview** for the thumbnail or **Open image** for the original. F2 edits your latest text. Ctrl O opens the latest image and Ctrl G toggles GIF playback.
- **Android** — Choose **Photo** or share a single image to Epistle from another app. Select a conversation and confirm the recipient. The sending app must grant read access to its content URI. Android loads thumbnails as you scroll.
- **Both** — GIF playback requires an explicit tap or click. A failed upload can resume with **Retry** while the transfer remains open. Closing the app can discard the local transfer. Re-select the file to start again. Previously viewed previews and originals are available offline until evicted from the 64 MiB per-account disk cache. Offline devices may retain cached copies until they reconnect.

The server accepts JPEG, static PNG and GIF up to 10 MiB, 8,192 pixels per side and 16 million pixels per image. GIFs are limited to 120 frames and 24 million canvas pixels across all frames. The original retains embedded metadata, including any location information. Back up the server's `media/` directory together with the database. Unreferenced originals and thumbnails are collected on a 30-second sweep. Incomplete uploads expire after 24 hours of inactivity.

## Wheatley preview

Wheatley is still in development. The default server stores questions and shows **Disconnected**. For a local demonstration, append `--fake-wheatley` to the server command above. The built-in adapter labels every answer **Simulation**. It needs no credentials, sends no network requests and cannot execute tools. It responds only to new events. Restarting the server drops pending simulated replies.

Upgrade both clients before opening an ongoing chat. Older clients cannot decode the new `assistant` conversation kind. The account ID `Wheatley` is reserved. Check for conflicting human names before upgrading.

- **Wheatley · Ongoing chat** reopens the same private conversation across devices. **Quick chat** always starts a separate session. Each request uses at most 24 messages and 32 KiB of message bodies from that session.
- **Archive** pauses a Quick Chat and cancels pending replies. **Restore** resumes its history. **Delete forever** removes the archived conversation from active storage. Manual deletion is the default. **Auto-delete in 7 days** starts a timer immediately, including while archived. **Keep** cancels the displayed deadline. The server sweeps at startup and every 30 seconds.
- Offline devices can retain copies until they sync. Deletion does not scrub storage media, backups, or logs and memory held by future providers or Wheatley. The simulator has no separate memory. A live integration will require a dedicated chat-only service identity and separate consent for durable memory. Never supply the Wheatley daemon owner credential.
- Room owners can switch from **Off** to **Mentions** (start a message with the exact account token `@Wheatley`), **Conversational** (every new human message) or **Proactive** (also allows unsolicited messages, demonstrated by an introduction). Members see the mode. Enabling access starts after the latest message. In Mentions mode, earlier messages since enabling access can accompany the mention. Turning access off cancels pending work and resets the history boundary on rejoin. Ownerless rooms such as General stay off.
- Type `/help` to see the command scope. In private, `/search` and `/cloud` explain consent. Only `/allow-search QUERY` or `/allow-cloud PROMPT` simulates authorization for that one argument, with no accompanying history. The search source is a fixture. Real web search, cloud inference, memory writes, coding and project tools are unavailable.

## Linux desktop

For a normal installation, start the server, run `target/debug/epistlectl data pair alice` on the server and open `target/debug/epistle-desktop` on Linux. Enter the server URL and the single-use code within five minutes. Use HTTPS through ruix-proxy for remote access. The desktop remembers the URL and device credential in a plaintext, owner-only `device.json` under the cache directory. Use separate cache directories for separate profiles. The environment-based credentials above override the saved device for testing.

Choose **+ New** to start a direct conversation, group or room. Use exact account names and separate group members with commas. Rooms start private. Use **Invite** to give someone the choice to join. Only enable earlier history if they should see messages from before they joined. Incoming invitations appear above conversations in the inbox.

The inbox shows unread counts, draft previews and muted conversations. Narrow windows show one pane at a time. **Inbox** returns to the list without discarding a draft. Clicking a quoted reply shows the original and the messages that followed it. **Back to latest** returns to the live conversation. Read receipts advance when online at the latest messages in a focused conversation. Desktop notifications use the session notification service and show conversation titles. Mute applies to this device and leaves unread counts intact.

**Quick chat** opens an independent Wheatley session. **Archive** in the conversation closes it. Use **Archive** in the inbox to search saved sessions by title or message content, restore one or confirm permanent deletion.

| Shortcut | Action |
| --- | --- |
| Ctrl N | Start a conversation |
| Ctrl K | Open a fresh quick chat |
| Ctrl F | Search the current inbox or archive |
| Alt ↑ / ↓ | Cycle through the filtered list |
| Ctrl I | Invite someone to a private room you manage |
| Ctrl R | Quote the latest message, then cycle through older ones |
| Ctrl M | Toggle mute |
| Enter | Submit the focused field or send a message |
| Esc | Leave the original message, cancel a reply or go back |
| Tab / Shift Tab | Move between fields |

## Android

See the [Android guide](android/README.md) for building and upgrading a signed APK, pairing, Google-independent UnifiedPush setup, Android Auto and device tests. Both apps now support pairing codes, rooms, replies and read receipts. Background delivery over a real VPN and car integration still require hardware verification.

## Devices and upgrades

Run the administration CLI as the service account, pointing it at the server's data directory. For a fresh installation, create the first user before starting the server and omit `--devices`. To add a phone to the local example, run the following commands while the server is running.

```sh
target/debug/epistlectl data users
target/debug/epistlectl data user-add carol
target/debug/epistlectl data pair alice
target/debug/epistlectl data devices
target/debug/epistlectl data revoke DEVICE_ID
```

Pairing prints a single-use code valid for five minutes. Redeem it over a trusted connection with `POST /v2/pair` and JSON `{"code":"…"}`. The returned `token` is the device credential. Both pairing screens perform this exchange. Device IDs in the list are fingerprints. Revocation takes effect on the next request and live sockets check once per second. A disconnected device can still read its local cache until it reconnects. Revocation is not a remote wipe.

**Upgrading from v1.** Stop the old server and back up the entire data directory and token map. Start the new server once with the original `--devices` file before running the CLI. It imports the map into `devices.json.v2` as token hashes. Subsequent starts ignore the bootstrap file so revoked credentials stay revoked. Protect or retire the original plaintext map separately. The database automatically migrates the snapshot to per-conversation records and a journal in one transaction. Restore the backup to roll back. Legacy rooms with multiple members retain their members but have no owner because v1 never recorded the creator.

## Messaging API

Use `Authorization: Bearer <device token>` for all operations except pairing. Both clients use v2. The legacy `/v1/chat` and `/v1/live` endpoints still return full authorized inboxes for older clients. Only v2 provides send deduplication.

Send one command per `POST /v2/chat`. For sends, generate a new request ID per intentional message and reuse it unchanged on retry. Successful sends return the original message ID even after a restart. Changing the payload with the same device and request ID returns HTTP 409. The examples below use illustrative IDs.

```json
{"op":"create","kind":"room","title":"Homelab","members":["alice"]}
{"op":"invite","chat":2,"user":"bob","history":false}
{"op":"accept","chat":2}
{"op":"moderator","chat":2,"user":"bob","enabled":true}
{"op":"send","chat":2,"body":"Hello","request_id":"example-1"}
{"op":"send","chat":2,"body":"Hi","reply_to":3,"request_id":"example-2"}
{"op":"read","chat":2,"through":4}
{"op":"edit","chat":2,"message":3,"body":"Updated wording"}
{"op":"react","chat":2,"message":3,"emoji":"👍"}
{"op":"delete_message","chat":2,"message":3}
{"op":"remove","chat":2,"user":"bob"}
{"op":"create","kind":"group","title":"Trip","members":["bob","carol"]}
{"op":"create","kind":"direct","title":"Alice and Bob","members":["bob"]}
{"op":"create","kind":"quick","title":"New question"}
{"op":"archive","chat":7,"archived":true}
{"op":"delete_quick","chat":7}
```

An empty member list at room creation makes the room public to the household. Otherwise the creator owns a private room and initial members see all history. Owners manage moderators. Owners and moderators can invite or remove ordinary members. The invitee accepts under their own credentials. History before acceptance is hidden unless explicitly granted. Quick chats are owner-only. Both clients expose invitations, replies and read receipts. Android also exposes moderator changes and member removal.

### Catch-up and offline use

1. Open `/v2/live` with the same authorization header. Each `sync` text frame is a wakeup. The shared client also checks every 15 seconds while active.
2. Start with `POST /v2/sync` and `{"cursor":0,"last":{}}`. The response lists visible and invited IDs, changed conversations with up to 64 new messages each, deletion IDs, a cursor and a `more` flag.
3. Merge metadata and pages, replace cached messages by ID from `patches` for edits and reactions, clear deleted bodies and drop inaccessible chats. Supply the last local message ID for each conversation, including zero for empty chats, e.g. `{"cursor":8,"last":{"1":4,"2":0}}`. While more pages remain, keep the prior cursor. Commit the final cursor with the merged inbox. On a stale nonzero cursor, restart from empty state.

Media uses the same bearer token. POST raw chunks of up to 256 KiB to `/v2/upload/{chat}/{uuid}/{offset}/{total}`, using byte offsets and a fresh UUID for each immutable file. Resume at the returned JSON byte offset. The final chunk publishes one message. GET `/v2/media/{chat}/{message}/thumb` or `/v2/media/{chat}/{message}/original` with the message ID. Room access and history boundaries apply to both variants.

The Rust core stores the inbox, cursor and durable send/read queue in redb, isolated by server URL and device credential. Desktop defaults to `~/.local/share/epistle` and respects `EPISTLE_CACHE`. Android uses app-private no-backup storage. Reuse the same credential to reopen the queue. Pending messages retry on reconnection. Failed requests require manual retry. Deleted messages retain their IDs for reply continuity.

This design targets a small homelab. Server startup loads conversations and journal metadata into memory, each mutation rewrites its conversation, and the local cache stores a serialized account record. Journal compaction and large-history performance testing remain future work.

## Verify

```sh
cargo fmt --all -- --check
cargo test --locked --workspace --exclude epistle-android
cargo test --locked -p epistle-android
cargo build --locked -p epistle-server -p epistle-desktop
python3 tests/smoke.py
```

After dependency fetching, Cargo accepts `--offline`. The smoke test uses a temporary Unix socket and database. See [the six-phase roadmap](PLAN.md) for limitations and next steps.
