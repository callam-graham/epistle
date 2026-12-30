# Epistle roadmap

The first goal is simple. Two people can keep a conversation going across Linux and Android, even if a phone loses WireGuard connectivity or the server restarts. The longer-term goal is a household messenger that also serves as the everyday place to talk to Wheatley.

**Phase 5 messaging implemented. Accessibility verification remains open.** Live Wheatley access awaits a chat-only service identity. The physical phone passed the USB trial. WireGuard, real background push, battery and car checks are pending. See the [Android test guide](android/README.md).

| Phase | Deliverable | Depends on |
| --- | --- | --- |
| [1](#1-messaging-foundation) | Reliable multi-device text messaging | Existing scaffold |
| [2](#2-linux-desktop) | Daily-use Iced client | Shared sync and account APIs |
| [3](#3-android-and-android-auto) | Compose client with independent notifications and optional car integration | Same APIs as desktop |
| [4](#4-wheatley) | Persistent Wheatley DM, isolated quick chats and controlled room participation | Membership events and a scoped Wheatley service identity |
| [5](#5-rich-messaging) | Images, animated GIFs, reactions and search | Reliable delivery and both client interfaces |
| [6](#6-ruix-deployment-and-recovery) | Reproducible installation and tested recovery | Stable storage layout and release builds |

Desktop and Android can progress together. Media work can proceed while Wheatley's service API evolves. Neither Android Auto nor a live model should block a text-only homelab trial.

## Starting point

- [x] Rust server with Axum, embedded SurrealDB/SurrealKV, file-based device tokens, TCP and Unix sockets.
- [x] Shared Rust protocol and client, Iced desktop app and Kotlin/Compose arm64 debug build via UniFFI.
- [x] Server operations for rooms, groups, DMs, replies and read positions. Both apps expose General and private quick chats.
- [x] Quick chat titles from first messages, archive, restore and deletion. A separate policy crate tests context selection. No messages go to a model yet.
- [x] Unit tests for access and read positions plus a [restart smoke test](tests/smoke.py). See the [README](README.md) for build and test commands.

The initial scaffold used full inbox polling. Phase 1 replaced that path with a durable outbox, WebSocket notifications and paged synchronization. See the [upgrade notes](README.md#devices-and-upgrades) before using an existing database.

## 1. Messaging foundation

### 1.1 Make sends safe to retry

- [x] Reproduce a lost acknowledgement in a test. Commit a message, drop the response, restart the server and retry the same request.
- [x] Generate a stable request ID in the Rust client before sending. Persist the authenticated device, request ID and result with the message. Reject reuse with different content.
- [x] Version the protocol and migrate the snapshot to per-conversation records and ordered events. Preserve IDs, memberships, replies, read positions and archived sessions. Test migration against a saved synthetic snapshot.

**First milestone.** The retry returns the original message ID. Both participants see exactly one copy. Two intentional sends with identical text have distinct IDs.

### 1.2 Synchronize devices

- [x] Page history and resume authorized events from a cursor. Use WebSockets for live changes and HTTP for catch-up. Recover safely from a stale cursor.
- [x] Put a redb cache and durable outbox in the shared Rust client. Scope them by server and account. Save events and their cursor together. Show pending, failed and retry states.
- [x] Keep read positions monotonic across devices. Reconcile deleted messages and lost room access on reconnect.

### 1.3 Manage access

- [x] Add an administration CLI for users, short-lived single-use pairing codes, device lists and revocation. Disconnect revoked devices.
- [x] Add room ownership, invitations, roles and explicit history visibility. Distinguish a private room with no remaining members from a room open to the household.
- [x] Check access on history, live delivery, replies and queued writes. Test membership changes during disconnection.

**Acceptance test.** Alice uses two devices and Bob uses one. Disconnect one of Alice's devices, queue a reply, restart both client and server, then reconnect. All three converge without missing or duplicate messages. Reading on either of Alice's devices updates the other. A revoked device receives no further events.

**Verification.** The [three-client integration test](crates/server/tests/recovery.rs) uses a real loopback server and separate redb caches. It covers interrupted delivery, restart, read convergence, deletion, membership loss, pairing, live socket closure and persistent revocation. The [Unix socket test](tests/smoke.py) discards an acknowledgement and retries after restart. The [migration test](crates/server/src/storage.rs) uses a [saved v1 snapshot](tests/fixtures/v1.json). Desktop offline delivery was exercised interactively. Phase 3 includes an arm64 phone trial.

## 2. Linux desktop

- [x] Replace environment-only setup with a connection and pairing screen. Keep command-line configuration for testing.
- [x] Build an inbox for DMs, groups, rooms and Wheatley. Add creation, invitations, unread counts, drafts per conversation and a compact layout for narrow niri tiles.
- [x] Add quoted replies, jump to original, read receipts, keyboard navigation, desktop notifications and per-room mute settings.
- [x] Keep Quick chat one action away. Make archived sessions searchable and confirm permanent deletion. Preserve drafts when switching conversations.

**Acceptance test.** On Wayland, pair a fresh account, create a room, invite a second user, reply by keyboard, mute the room and reopen the client offline. Check the saved draft, history and unread state at narrow and full widths.

**Verification.** Exercised native Wayland under niri with a disposable server, a paired desktop and a second account using the API. Created a private room, invited the second account, replied with Ctrl R and muted with Ctrl M. Reopened offline at 390 and 1080 logical pixels and verified the draft, quoted history, read receipt, mute setting and unread count. Also verified desktop notification delivery through Dunst. See [desktop tests](crates/desktop/src/tests.rs) and the [desktop guide](README.md#linux-desktop).

## 3. Android and Android Auto

### 3.1 Test background delivery early

- [x] Prototype opaque wakeups and authenticated fetches with a test distributor on a Google-free emulator.
- [ ] Verify a self-hosted UnifiedPush distributor over WireGuard on a physical phone without Google Play Services.
- [ ] Record notification latency, missed or duplicate alerts and overnight battery use in Doze, after reboot, and across VPN loss and recovery. Compare with foreground-only sync. Document manual refresh when no distributor is available.

### 3.2 Complete the phone client

- [x] Keep networking, persistence, retries and conversation state in Rust. Expose typed operations through UniFFI. Use Kotlin for Compose, lifecycle, platform credential storage and notifications.
- [x] Add pairing, inbox and room management, swipe-to-reply, read receipts, notification channels and lock-screen privacy. Preserve drafts through rotation and process recreation.
- [x] Verify foreground messaging and catch-up on resume on a physical arm64 device without a distributor.
- [ ] Verify background wakeups and notification actions on a physical arm64 device with a distributor.
- [x] Document a signed APK install and upgrade path.

### 3.3 Add optional car messaging

- [x] Follow the [Android Auto messaging guide](https://developer.android.com/training/cars/communication/notification-messaging). Implement MessagingStyle, voice reply via RemoteInput, mark-as-read and the automotive descriptor for eligible human chats.
- [x] Keep car integration optional. Exclude Wheatley commands and privileged approvals.
- [ ] Test with the Desktop Head Unit and then a parked vehicle.

**Acceptance test.** A phone without Google services receives a message while idle, replies from its notification and catches up after VPN recovery without duplicate alerts. Separately, verify spoken reply and mark-as-read on an Android Auto setup. Record the two results independently.

## 4. Wheatley

- [x] Build a local fake adapter with explicit simulated and disconnected states. Keep the daemon owner credential out of Epistle.
- [x] Offer a persistent DM and isolated Quick Chats. Bound context, pause on archive, resume on restore and cancel late replies.
- [x] Default to manual deletion. Offer seven-day expiry with a visible date and [document retention](README.md#wheatley-preview).
- [x] Support disabled, mention-only, conversational and proactive room modes. Resolve the reserved account ID, exclude pre-join history and recheck access before publication.
- [x] Simulate allowlisted commands, one-request consent for cloud and search, and source display. Deny durable memory and privileged tools.
- [ ] Once Wheatley provides a dedicated chat-only identity, connect the live adapter and test outages. Verify real search citations, provider consent and separate memory authorization before enabling those capabilities.

**Verification.** The [policy tests](crates/wheatley/src/lib.rs) inspect adapter inputs. The [server integration test](crates/server/tests/recovery.rs) covers session isolation, room permissions, delayed responses and restart. The [expiry test](crates/server/src/assistant.rs) reopens the database after deletion. The Linux client and Android 15 emulator shared an ongoing simulated conversation.

**Acceptance test.** Put a unique phrase in one quick chat. Inspect the fake adapter's inputs for another quick chat, a persistent DM and a shared room. None contains that phrase. Restore the original session and verify its own history returns. Remove Wheatley or archive the chat mid-request and verify no late response appears. With cloud access disabled, verify no external request occurs.

## 5. Rich messaging

- [x] Store originals and thumbnails under the server data directory. Authorize every upload and download by conversation. Limit file size, decoded dimensions and GIF frames. Clean up abandoned uploads.
- [x] Add Linux paste and drag-and-drop, Android photo picker and share intents, transfer progress, retry, local cache limits and controls for animated GIF playback.
- [x] Add emoji reactions, edits, deletions and local search. Keep quoted replies coherent after edits or deletion. Search only currently accessible cached conversations.
- [ ] Check keyboard access, screen-reader labels, contrast, text scaling and reduced motion on both clients.

**Verification.** The [integration test](crates/server/tests/recovery.rs) interrupts an upload, restarts the server, retries the last chunk, reopens cached images offline and checks access after removal. [Decoder tests](crates/server/src/media.rs) exercise malformed input and limits. Linux and an Android 15 emulator exchanged a PNG and animated GIF in both directions. Android picker and share intents, 130% Android text, accessibility image labels, manual playback, desktop F2 and selected color contrasts were checked. The Linux paste test used a clipboard fixture. Real clipboard and drag-and-drop input, physical phone media testing and full screen-reader navigation remain unverified.

**Acceptance test.** Send a photo and animated GIF in both directions, interrupt a transfer, resume it and reopen offline. Confirm a removed member cannot fetch the original or thumbnail. Oversized and malformed media must fail without crashing either client.

## 6. ruix deployment and recovery

- [ ] Follow the [ruix application contract](https://github.com/callam-graham/ruix/blob/main/docs/manual/src/building-apps.md). Put the package and Steel service type in the ruix channel. Use a native container for long-lived WebSockets and embedded storage.
- [ ] Verify locked offline builds and tests, run ruix package lint, declare outgoing destinations and keep credentials in files. Run unprivileged under steelman with one persistent data directory.
- [ ] Expose the Unix socket through ruix-proxy to WireGuard peers. Test WebSocket upgrades, shutdown on SIGTERM, restart after a crash and logs free of tokens and message bodies.
- [ ] Document backup and restore for consistent database and media state. Test a generation rollback alongside a compatible data restore. Record how revoked devices remain revoked after recovery.

**Acceptance test.** Deploy on a clean test machine, pair Linux and Android, exchange messages and media, then restore onto a fresh instance. Compare history, memberships, read positions, archives and attachment hashes. Verify revoked credentials still fail before trusting the service with household data.

## Deferred

Checklists belong in Wheatley and can be surfaced here later. Live voice and video calls, federation, public registration and end-to-end encryption are outside this roadmap. The current design trusts the server and its backups with plaintext conversation history.
