# SRS sample app

A small Tauri 2 app with SRS inside it. It keeps notes and tasks in a database
on the device, with no server and no login. Its screens are built from the
schemas in `schemas/`, so it doubles as a starting point for your own app.

- `schemas/`: the app's schema files, built into the app. Change or add one and
  the next start migrates the data.
- `src/`, `index.html`, `style.css`: the screens, in TypeScript.
- `src-tauri/`: the Rust core. It opens the store in the app's data folder and
  answers the screens' requests (`src-tauri/src/lib.rs`).
- `bridge/`: serves the screens to an ordinary browser, for testing.
- `check.ts`: drives the screens in headless Chrome through the bridge.

The book's chapter _SRS on a device_ describes the library underneath.

## Run it on your computer

1. Install Rust (rustup.rs) and Bun (bun.sh).
2. On Linux, install the webview libraries:
   `sudo apt install libwebkit2gtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev`.
   Windows and macOS have theirs already.
3. In this folder, run `bun install`.
4. Run `bun tauri dev`. A window opens with the app.

`bun run check` tests the screens in headless Chrome instead.

## Make a desktop installer

Tauri makes installers only for the system it runs on. Build on Windows for
Windows, on macOS for macOS, and on Linux for Linux.

1. Do the steps in *Run it on your computer* above.
2. On Windows, install the Microsoft C++ Build Tools (the "Desktop development
   with C++" workload). Windows 10 and 11 already have WebView2.
3. On macOS, install the Xcode command line tools: `xcode-select --install`.
4. In this folder, run `bun tauri build`.
5. Find the installers in `src-tauri/target/release/bundle/`.

| System | Installers | Folder under `bundle/` |
| --- | --- | --- |
| Windows | `.msi` and setup `.exe` | `msi/`, `nsis/` |
| macOS | `.app` and `.dmg` | `macos/`, `dmg/` |
| Linux | `.deb`, `.rpm` and `.AppImage` | `deb/`, `rpm/`, `appimage/` |

To make only one kind, name it: for example `bun tauri build --bundles deb`.
The first Windows build and the first AppImage build download their tools.

These installers are not signed. Windows SmartScreen and macOS Gatekeeper
then warn the person who opens them. For a few people you trust, that is
acceptable: on Windows, choose *More info*, then *Run anyway*; on macOS,
right-click the app and choose *Open*. To give the app to the public, sign it
with a code-signing certificate for Windows, and with an Apple Developer ID for
macOS. The Tauri documentation explains both.

## Put it on an Android phone

The easy way uses the APK that CI builds on every push:

1. On GitHub, open the repository's **Actions** tab and the latest **CI** run.
2. Under **Artifacts**, download `srs-sample-android` and unzip it. The `.apk`
   file inside is the app.
3. On the phone, allow installing apps from your browser or file manager
   (Android asks the first time you open an APK; say yes for that app).
4. Copy the `.apk` to the phone and open it to install.

It is a debug build, signed with a throwaway key: fine for trying out, not for
the Play Store.

## Build the Android app yourself

1. Install Android Studio. In its SDK Manager, install an SDK platform, the
   **NDK (Side by side)** and the **Android SDK Command-line Tools**.
2. Set `ANDROID_HOME` to the SDK folder and `NDK_HOME` to the NDK folder
   inside it (`$ANDROID_HOME/ndk/<version>`), and `JAVA_HOME` to the JDK that
   comes with Android Studio.
3. Add the Rust targets:
   `rustup target add aarch64-linux-android x86_64-linux-android`.
4. In this folder, run `bun tauri android init`, then
   `bun tauri icon app-icon.png`.
5. With a phone plugged in (USB debugging on) or an emulator running, run
   `bun tauri android dev` to run it there, or
   `bun tauri android build --apk` to make an APK.

## Make it your own app

1. Change `identifier` and `productName` in `src-tauri/tauri.conf.json`: the
   identifier is the app's permanent name on the phone.
2. Put your schema files in `schemas/` and list them in
   `src-tauri/src/schemas.rs`, with their types in the order the tabs show
   them.
3. Replace `app-icon.png` and run `bun tauri icon app-icon.png`.
