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
   - Desktop & Android local GGUF LLM (`llama-cpp-2`): `--features local-llama` (enabled by default)
   - Mobile NPU/Metal/Vulkan bridge stub: `--features mobile-npu`

4. **On-Device Offline Scene Art (`stable-diffusion.cpp` isolated shared library):**
   To avoid `ggml` symbol collisions with `llama-cpp-2`, `stable-diffusion.cpp` is compiled into a
   separate symbol-isolated dynamic library (`libforge_sd.so` on Android, `forge_sd.dll` on Windows)
   loaded on demand via `libloading` (`RTLD_LOCAL`) with load-generate-unload semantics.
   ```powershell
   # Build Android arm64-v8a libforge_sd.so and install into jniLibs/arm64-v8a/
   powershell -ExecutionPolicy Bypass -File scripts\build-sd-bridge.ps1 -Target android

   # Optional: also build desktop Windows forge_sd.dll
   powershell -ExecutionPolicy Bypass -File scripts\build-sd-bridge.ps1 -Target windows
   ```
   Then download **SD-Turbo (Q4_0 or Q8_0 GGUF)** and optional **TAESD Fast Tiny VAE** directly in
   **Settings → Audio & Art → On-Device SD (Offline)** or **Settings → On-Device Models**.

## Milestone 6: Zero-Relay P2P Multiplayer & LAN Discovery
Direct P2P multiplayer (`crates/rpg-net`) uses UDP hole-punching + QUIC and LAN mDNS (`_forgefable._udp.local.`) with zero Forge & Fable relay servers.

1. **Android (`AndroidManifest.xml` & `ForgeFableMobilePlugin.kt`):**
   - Required permissions in `src-tauri/gen/android/app/src/main/AndroidManifest.xml`:
     - `android.permission.INTERNET`
     - `android.permission.ACCESS_NETWORK_STATE`
     - `android.permission.ACCESS_WIFI_STATE`
     - `android.permission.CHANGE_WIFI_MULTICAST_STATE`
   - Android drops incoming UDP multicast packets (`224.0.0.251:5353`) by default to conserve battery. `MultiplayerManager` calls `mobile_bridge.set_multicast_lock(true)` while LAN advertising or scanning is active, which acquires a non-reference-counted `WifiManager.MulticastLock("forge_fable_mdns")` in `ForgeFableMobilePlugin.kt` and releases it immediately once scanning/hosting ends.

2. **iOS (`Info.plist`):**
   - Add the following keys to `src-tauri/gen/apple/forge-and-fable_iOS/Info.plist` so iOS allows LAN mDNS discovery and direct local UDP/QUIC sockets:
     ```xml
     <key>NSLocalNetworkUsageDescription</key>
     <string>Forge &amp; Fable uses your local network to discover and connect directly to nearby co-op tabletop games.</string>
     <key>NSBonjourServices</key>
     <array>
       <string>_forgefable._udp</string>
     </array>
     ```
   - `ForgeFableMobilePlugin.swift` implements `setMulticastLock` as a safe no-op because iOS manages multicast entitlements declaratively via `Info.plist`.
