# Forge & Fable — Tauri v2 Android & iOS Mobile Setup (Milestone 5)

This directory contains the native mobile plugin sources wired to `src-tauri/src/mobile_bridge.rs`
for **Android Keystore / iOS Keychain `SecretStore`**, **native RAM/SoC/disk hardware probing**,
and **screen keep-awake guards** during resumable GGUF model downloads.

## Minimum Targets (`src-tauri/tauri.conf.json`)
- **Android:** `minSdkVersion: 26` (Android 8.0 Oreo+, required for hardware-backed AES-GCM Keystore & Vulkan)
- **iOS:** `minimumSystemVersion: "15.0"` (Metal GPU & modern Keychain APIs)
- **Capabilities:** `src-tauri/capabilities/mobile.json` (`platforms: ["android", "iOS"]`)

## Initializing & Wiring Native Mobile Projects
1. **Android:**
   ```bash
   cargo tauri android init
   ```
   Copy `src-tauri/mobile/android/ForgeFableMobilePlugin.kt` into:
   `src-tauri/gen/android/app/src/main/java/com/forgeandfable/app/ForgeFableMobilePlugin.kt`
   (Package `com.forgeandfable.app` matches `ANDROID_PLUGIN_PACKAGE` in `mobile_bridge.rs`.)

2. **iOS (macOS + Xcode):**
   ```bash
   cargo tauri ios init
   ```
   Add `src-tauri/mobile/ios/ForgeFableMobilePlugin.swift` to the generated Xcode Swift package /
   target exposing `@_cdecl("init_plugin_forge_fable_mobile")`.

3. **Optional On-Device Inference Features:**
   - Desktop local GGUF stub: `--features local-llama`
   - Mobile NPU/Metal/Vulkan bridge stub: `--features mobile-npu`
