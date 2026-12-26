# enoxian for Android

A chat-only client: channels, members, messages and agents, without the
Circle's files. Kotlin and Jetpack Compose on top of
[`crates/enoxian-mobile`](../../crates/enoxian-mobile), which holds everything
that is not a screen.

## Build

You need a JDK (17 or later), the Android SDK with NDK 27, and Rust with the
phone's target:

```sh
rustup target add aarch64-linux-android
export ANDROID_HOME=~/Android/Sdk
cd mobile/android
./gradlew :app:installDebug
```

`build-core.sh` compiles the core and generates its Kotlin side with every
build. For an emulator on a PC, add its architecture:
`rustup target add x86_64-linux-android` and `-Pabis="arm64-v8a x86_64"`.

Android only installs an update signed with the same key. A debug build uses
your own debug key; set `ENOXIAN_DEV_KEYSTORE` to a keystore in the debug
format to share one between computers.

## Test

```sh
./scripts/test-android.sh
```

This starts a desktop daemon and runs the app against it on this computer, no
phone or emulator needed. Set `ENOXIAN_TEST_SHOTS` to a folder to keep pictures
of the screens. `./scripts/test-phone.sh` tests the core alone, pairing
included.

## Limits

- **Only while it runs.** Android stops the app some time after it leaves the
  screen, and nothing wakes it for a new message. It catches up when opened.
- **Attachments** show as names.
- **Keys** are in the app's private storage, left out of backups and transfers
  to a new phone, but not yet wrapped with the Android Keystore.
