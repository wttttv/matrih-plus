# Matrih+

Matrih+ is a macOS app for managing your own Instagram and Threads accounts on Android. Organize media, prepare posts, and schedule supported tasks from your Mac. Spending less time on routine steps leaves more room for content and a consistent posting cadence, which can help more people discover your work over time.

## Requirements

- A Mac with Apple silicon and Xcode Command Line Tools.
- Stable Rust and Cargo, plus Node.js 22.12 or later and npm.
- JDK 17 or a compatible JDK, with `JAVA_HOME` set.
- [Android SDK](https://developer.android.com/tools) Platform 34 and Build Tools 35.0.0, with `ANDROID_HOME` set. Install Platform Tools (`adb`) to connect a phone.

## Build from source

Run these commands from the repository root.

```sh
npm ci
android/package.sh
npm run build
```

The [Android build script](android/package.sh) builds the two Matrih+ APKs from source. The desktop build creates `Matrih+.app` in the repository root. Open `Matrih+.app`, then go to **Devices** and click **Open screen** next to your device.

On the first build, npm downloads the [official scrcpy v3.1 server](https://github.com/Genymobile/scrcpy/releases/tag/v3.1) from Genymobile and verifies its SHA-256 before bundling it. Later builds reuse the verified file.

## Limitations

- Supported workflows can change when Instagram or Threads updates its Android app. Use Matrih+ with accounts and devices you manage, and follow each platform's terms.
- Public IP lookup is disabled by default. To enable it in the Android companion app, set `matrihPublicIpEndpoint` to an HTTPS endpoint that returns a plain-text IP address in your local Gradle properties.
- Custom scripts use the `MATRIH_API_BASE`, `MATRIH_SESSION_ID`, and `MATRIH_SERIAL` environment variables.
- The local macOS build is ad hoc signed. A notarized installer is unavailable.

## License

The original Matrih+ source code is licensed under the [Apache License 2.0](LICENSE). The [third-party notices](src-tauri/resources/THIRD_PARTY_NOTICES.md) cover scrcpy and the modifications to SheetJS CE.
