# Epistle for Android

The phone client uses Compose and typed UniFFI bindings. Rust owns inbox synchronization, message state, drafts and the outbox. Android Keystore protects the device token. Cached messages and drafts live in app-private no-backup storage and are not separately encrypted. Uninstalling or clearing storage removes local drafts, credentials and unsent messages.

## Build and install

From the repository root, set ANDROID_HOME and install JDK 21, SDK 36, Android build tools 36, NDK 26.3.11579264, cargo-ndk and the aarch64-linux-android target. Run the Rust script before Gradle, including after a clean build. For an x86_64 emulator install x86_64-linux-android and set EMULATOR=1 when running the script.

```sh
./android/build-rust.sh
cd android
./gradlew :app:assembleDebug
apk=app/build/outputs/apk/debug/app-debug.apk
"$ANDROID_HOME/build-tools/36.0.0/apksigner" verify --verbose "$apk"
adb devices
adb -s "$SERIAL" install -r "$apk"
```

Set SERIAL to the intended authorized device. Debug builds use the local Android debug signing identity. For a USB-only trial, run a disposable server on loopback and use `adb -s "$SERIAL" reverse tcp:8484 tcp:8484`. The app's default address uses that tunnel. For regular use enter the HTTPS address of ruix-proxy reachable over WireGuard. Generate a fresh five-minute code with `target/debug/epistlectl data pair alice` on the server. Use **Pair device** and allow notifications.

For private distribution use a dedicated backed-up signing key outside the checkout. Build the Rust library first. From the android directory run the following with KEYSTORE pointing to that key. The signing tool prompts for passwords.

```sh
./gradlew :app:assembleRelease
tools="$ANDROID_HOME/build-tools/36.0.0"
"$tools/zipalign" -P 16 -f 4 app/build/outputs/apk/release/app-release-unsigned.apk build/aligned.apk
"$tools/apksigner" sign --ks "$KEYSTORE" --out build/epistle.apk build/aligned.apk
"$tools/apksigner" verify --verbose --print-certs build/epistle.apk
adb -s "$SERIAL" install -r build/epistle.apk
```

Keep the application ID and signing identity stable, increment versionCode for releases and verify the signer before upgrading. Debug and release keys normally differ. If Android rejects an upgrade, preserve the installation and check the signer before taking any destructive action.

## Background messages

Foreground sync works independently of push. If no distributor is installed, open the inbox and tap **Refresh**. No Firebase SDK or Google account is required. To enable background delivery:

1. Configure a self-hosted [UnifiedPush distributor](https://unifiedpush.org/developers/implementations/) on the phone. Use a backend supporting plain HTTP POST wakeups. The server must be able to reach the returned endpoint over your private network.
2. Start epistle-server with an additional argument such as `--push-base https://push.home.example/up/`. Replace the example with your distributor's actual dedicated origin and path prefix, ending in a slash. Other origins, paths outside the prefix and redirects are rejected. Omit the option to disable outbound push. Include this host in the ruix service's permitted destinations.
3. Open **Alerts**, choose the distributor, then reopen Alerts to check registration. The server stores endpoints alongside device fingerprints. Treat the registry as private. Use **Disable background push** to unregister.

A new human message triggers a best-effort POST containing only the constant `sync` to each eligible recipient device. The distributor can observe timing. The phone retrieves authorized messages through the normal API. WorkManager retries temporary outages. Missed wakeups catch up on reconnect or refresh. Notifications are private with a generic public version. Android's lock-screen preferences control whether private text is visible. Quick chats have no notifications or car actions.

## Verification

A Google-free Android 15 x86_64 emulator passed pairing, private room creation, swipe-to-reply, draft restoration after process death, and an in-place signed debug upgrade. A disposable test distributor bridged a local HTTP endpoint to UnifiedPush broadcasts. A background message reached the stopped process, a repeated wakeup retained the same notification, and mark-as-read updated the server. With the server offline, an inline reply and read receipt queued and replayed once after restart. This fixture did not exercise a real distributor over WireGuard.

### Physical USB trial

A Samsung Galaxy S20 FE 5G (SM-G781W, Android 13, arm64) ran the 0.2 debug build from `79243bb` against a disposable server over ADB reverse. Google Play Services was present. No UnifiedPush distributor was installed.

- Pairing, private room creation, invitations and delivery passed with two synthetic accounts. Swipe-to-reply preserved the parent message ID. Read receipts worked in both directions.
- A draft survived rotation and a cold start. With the server stopped, a queued message survived another cold start and arrived exactly once after server recovery.
- A message sent while the app was in the background appeared on resume. Manual refresh kept the unread count at one. Android posted a private notification with two actions. Invoking those actions on the phone remains untested.
- A private Quick Chat could be archived and restored. The second account could not see it in sync. Wheatley was disconnected. Revoking the phone returned it to pairing.

This run verified catch-up on resume. Idle wakeups, WireGuard recovery, battery use and Android Auto still need separate trials.

### Physical phone checklist

Use two disposable accounts and record device model, OS, distributor, VPN configuration and build. Use synthetic messages only.

- Pair over USB first, then remove the ADB reverse mapping and pair a separate test profile over WireGuard. Check creation, invitations, foreground delivery, receipts, rotation, process restart, notification privacy and draft restoration.
- Compare foreground-only and distributor-enabled runs. Send numbered messages with the screen off, in Doze, after reboot and unlock, and across a WireGuard disconnect. Record send and alert times, missed and duplicate IDs, notification reply and mark-read results. Confirm manual refresh works with the distributor disabled.
- For an overnight comparison record elapsed time, charge change, screen-on time and battery statistics under comparable conditions for each mode. Do not infer battery performance from emulator results.
- Separately, on a compatible Android Auto phone, test the [Desktop Head Unit](https://developer.android.com/training/cars/testing/dhu) and then a parked vehicle. Verify human chat readout, dictated reply, mark-read and absence of Wheatley actions. The optional Android Auto host uses Google software. No dedicated car UI or privileged actions are exposed.
