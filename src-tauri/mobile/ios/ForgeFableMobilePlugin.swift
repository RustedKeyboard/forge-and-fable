import Foundation
import Security
import Tauri
import UIKit

private class SetSecretArgs: Decodable {
  let service: String
  let key: String
  let value: String
}

private class KeyArgs: Decodable {
  let service: String
  let key: String
}

private class DownloadGuardArgs: Decodable {
  let modelId: String
  let active: Bool
  let downloadedBytes: UInt64
  let totalBytes: UInt64?
}

private class MulticastLockArgs: Decodable {
  let enabled: Bool
}

/// Tauri v2 iOS native plugin for Forge & Fable (Milestone 5).
///
/// Bridges:
///  1. SecretStore -> iOS Keychain (kSecClassGenericPassword, AfterFirstUnlockThisDeviceOnly)
///  2. Hardware Profiler -> ProcessInfo.physicalMemory, Apple Silicon identifier, volume free bytes
///  3. Model Downloader -> Idle timer guard while large GGUF transfers are active
class ForgeFableMobilePlugin: Plugin {
  @objc public func setSecret(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(SetSecretArgs.self)
    guard let data = args.value.data(using: .utf8) else {
      invoke.reject("unable to UTF-8 encode secret")
      return
    }

    let baseQuery: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: args.service,
      kSecAttrAccount as String: args.key,
    ]
    SecItemDelete(baseQuery as CFDictionary)

    var insertQuery = baseQuery
    insertQuery[kSecValueData as String] = data
    insertQuery[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly

    let status = SecItemAdd(insertQuery as CFDictionary, nil)
    if status == errSecSuccess {
      invoke.resolve(["ok": true])
    } else {
      invoke.reject("Keychain SecItemAdd failed with OSStatus \(status)")
    }
  }

  @objc public func getSecret(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(KeyArgs.self)
    let query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: args.service,
      kSecAttrAccount as String: args.key,
      kSecReturnData as String: true,
      kSecMatchLimit as String: kSecMatchLimitOne,
    ]

    var item: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &item)
    if status == errSecItemNotFound {
      invoke.resolve(["value": NSNull()])
      return
    }
    guard status == errSecSuccess, let data = item as? Data,
          let value = String(data: data, encoding: .utf8) else {
      invoke.reject("Keychain SecItemCopyMatching failed with OSStatus \(status)")
      return
    }
    invoke.resolve(["value": value])
  }

  @objc public func deleteSecret(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(KeyArgs.self)
    let query: [String: Any] = [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: args.service,
      kSecAttrAccount as String: args.key,
    ]
    let status = SecItemDelete(query as CFDictionary)
    if status == errSecSuccess || status == errSecItemNotFound {
      invoke.resolve(["ok": true])
    } else {
      invoke.reject("Keychain SecItemDelete failed with OSStatus \(status)")
    }
  }

  @objc public func getDeviceHardwareInfo(_ invoke: Invoke) {
    let totalRamMb = ProcessInfo.processInfo.physicalMemory / (1024 * 1024)
    let homeUrl = URL(fileURLWithPath: NSHomeDirectory())
    let values = try? homeUrl.resourceValues(forKeys: [
      .volumeAvailableCapacityForImportantUsageKey,
      .volumeTotalCapacityKey,
    ])
    let freeDiskMb = UInt64(max(0, values?.volumeAvailableCapacityForImportantUsage ?? 0)) / (1024 * 1024)
    let totalDiskMb = UInt64(max(0, values?.volumeTotalCapacity ?? 0)) / (1024 * 1024)

    var sysinfo = utsname()
    uname(&sysinfo)
    let machine = withUnsafePointer(to: &sysinfo.machine) {
      $0.withMemoryRebound(to: CChar.self, capacity: 1) { String(cString: $0) }
    }

    invoke.resolve([
      "totalRamMb": totalRamMb,
      "availableRamMb": totalRamMb / 2,
      "freeDiskMb": freeDiskMb,
      "totalDiskMb": totalDiskMb,
      "socName": "Apple Silicon (\(machine))",
      "socManufacturer": "Apple",
      "socModel": machine,
      "accelerator": "metal",
      "osVersion": "iOS \(UIDevice.current.systemVersion)",
      "lowMemoryDevice": totalRamMb < 6144,
      "npuDetected": true,
      "npuName": "Apple Neural Engine",
      "hasVulkan": false,
      "hasHexagonRpc": false,
      "hasHexagonSkels": false,
      "hexagonAdspPathConfigured": false,
    ])
  }

  @objc public func setDownloadGuard(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(DownloadGuardArgs.self)
    DispatchQueue.main.async {
      UIApplication.shared.isIdleTimerDisabled = args.active
    }
    invoke.resolve(["ok": true])
  }

  /// No-op on iOS: LAN mDNS permissions are declared via `NSLocalNetworkUsageDescription`
  /// and `NSBonjourServices` (`_forgefable._udp`) in `Info.plist`.
  @objc public func setMulticastLock(_ invoke: Invoke) throws {
    _ = try invoke.parseArgs(MulticastLockArgs.self)
    invoke.resolve(["ok": true, "held": false])
  }
}

@_cdecl("init_plugin_forge_fable_mobile")
func initPlugin() -> Plugin {
  return ForgeFableMobilePlugin()
}
