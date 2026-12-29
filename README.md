<img src="assets/icon.svg" width="64" height="64" alt="">

# Epistle

A private messenger for a ruix homelab. Epistle runs one Rust server with an Iced desktop app and a Kotlin/Compose Android app sharing a Rust client through UniFFI.

**Early development.** Try it with disposable data. Both apps can exchange text in General and create private, separate Wheatley quick chats. Quick chats currently store your questions only. No model receives them. Archive closes a session, Restore reopens it and Delete forever removes it from the active database. Archives persist until deleted. Removal does not erase backups.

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

Set EPISTLE_SERVER to change the base URL. Multiple tokens can map to one username. Restart the server to reload devices. Keep the token map private. Every device can see General. Messages and tokens are plaintext at rest.

For ruix, run unprivileged in a native container with a private state directory and a separate file for credentials. Use `--listen unix:/run/epistle/http.sock` with a writable runtime directory behind ruix-proxy. Expose only the proxy to WireGuard peers. Keep plain TCP on loopback. Packaging and the Steel service belong in the ruix channel.

## Android (arm64)

Install JDK 21, Android SDK 36, an NDK (tested with 26.3.11579264), cargo-ndk and the aarch64-linux-android Rust target. Set ANDROID_HOME. Regenerate bindings after Rust changes.

```sh
./android/build-rust.sh
cd android
./gradlew :app:assembleDebug
```

The APK is under app/build/outputs/apk/debug. For USB testing use `adb reverse tcp:8484 tcp:8484` and the default loopback URL. Enter a separate device token. Credentials are in memory only. The Rust client uses bundled public roots for HTTPS. Android Auto, background notifications and distribution are pending.

## API

Send a JSON command to `POST /v1/chat` with `Authorization: Bearer <device token>`. A successful response contains the authenticated user's complete inbox. The optional `/v1/live` WebSocket uses the same header and streams filtered inbox snapshots. The clients currently poll every three seconds. Example commands, with illustrative IDs:

```json
{"op":"sync"}
{"op":"create","kind":"room","title":"Homelab"}
{"op":"create","kind":"group","title":"Trip","members":["bob","eve"]}
{"op":"create","kind":"direct","title":"Alice and Bob","members":["bob"]}
{"op":"create","kind":"quick","title":"New question"}
{"op":"send","chat":1,"body":"Hello"}
{"op":"send","chat":1,"body":"Hi","reply_to":2}
{"op":"read","chat":1,"through":3}
{"op":"archive","chat":4,"archived":true}
{"op":"delete_quick","chat":4}
```

An empty room membership list means everyone. Explicit membership includes the creator. Quick chats are owner-only. IDs are server-assigned. The UI currently offers creation of quick chats only. Use the API for other conversation types, replies and read positions.

## Verify

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
cargo build --locked -p epistle-server -p epistle-desktop
python3 tests/smoke.py
```

After dependency fetching, Cargo accepts `--offline`. The smoke test uses a temporary Unix socket and database. See [the six-phase roadmap](PLAN.md) for limitations and next steps.
