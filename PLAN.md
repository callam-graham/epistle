# Epistle development plan

## Conversation model

Keep human history by default. Give Wheatley a persistent DM alongside a prominent Quick chat action. A new question always starts with an empty context. Title it from the first message. Never include the user's other sessions in an inference request. Archive makes a thread read-only until explicitly restored. Offer optional time-based expiry later, with clear treatment of backups and model-side retention. Keep checklists in Wheatley and coding and project management in its dedicated app.

## Next milestones

1. Replace the single JSON snapshot in embedded SurrealKV with transactional per-chat records and an ordered event log. Add idempotent sends, pagination, reconnect cursors, redb cache and outbox. Verify duplicate retries, two-device reads, outages and restart. Add device enrolment and revocation, room roles and invitations. Expose replies and read positions in both UIs.
2. Prototype Google-independent notifications on physical phones using a self-hosted UnifiedPush setup reachable over WireGuard. Send opaque wakeups and retrieve authorized messages through the Rust client. Test Doze, reboot, VPN loss, battery consumption and devices without Play Services. Provide manual sync when push is unavailable.
3. Use the [Android Auto messaging notification interface](https://developer.android.com/training/cars/communication/notification-messaging) for eligible human conversations. Add MessagingStyle, reply via RemoteInput, mark-as-read, and the automotive descriptor together. Validate with the Desktop Head Unit and a real car. No dashboard for AI commands or privileged approvals. Android Auto itself is optional and Google-dependent.
4. Connect a separate Wheatley adapter once scoped chat-only credentials and cloud inference consent are available. Never give Epistle Wheatley's owner token. Map each quick chat to an independent session. The policy crate selects a bounded context from one authorized chat. Wire structured mentions, reply targets, allowlisted commands and membership checks into the server. Recheck before publishing and discard late responses after removal, archive or deletion. Test cross-room leakage and explicit permissions for search, external models and durable memory.
5. Add authenticated image and animated GIF transfers, bounded decoding, thumbnails, and local media cache. Add desktop notifications, Android sharing, search and accessibility testing. Video calling is out of scope.
6. Package the foreground service in the ruix channel, test proxy upgrades and SIGTERM, and verify backup and restore with synthetic data before using real conversations.
