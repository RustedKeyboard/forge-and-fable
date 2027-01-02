package com.forgeandfable.app

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import android.os.StatFs
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.system.Os
import android.util.Base64
import android.view.WindowManager
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.forgeandfable.app.art.BgRemover
import com.forgeandfable.app.art.QnnArtRunner
import java.io.File
import java.security.KeyStore
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

@InvokeArg
class SetSecretArgs {
    var service: String = "com.forgeandfable.app"
    var key: String = ""
    var value: String = ""
}

@InvokeArg
class KeyArgs {
    var service: String = "com.forgeandfable.app"
    var key: String = ""
}

@InvokeArg
class DownloadGuardArgs {
    var modelId: String = ""
    var active: Boolean = false
    var downloadedBytes: Long = 0
    var totalBytes: Long? = null
}

@InvokeArg
class MulticastLockArgs {
    var enabled: Boolean = false
}

@InvokeArg
class ProbeNativeArtArgs {
    var modelsDir: String = ""
}

@InvokeArg
class RunQnnArtArgs {
    var kind: String = "scene_backdrop"
    var packDir: String = ""
    var prompt: String = ""
    var negativePrompt: String = ""
    var width: Int = 512
    var height: Int = 384
    var steps: Int = 4
    var seed: Long = 42L
    var outputPath: String = ""
    var outputFormat: String = "png"
}

@InvokeArg
class RemoveBgArgs {
    var inputPath: String = ""
    var outputPath: String = ""
    var modelPath: String? = null
    var releaseAfter: Boolean = false
}

/**
 * Tauri v2 Android native plugin for Forge & Fable (Milestone 5).
 *
 * Bridges:
 *  1. SecretStore -> AndroidKeyStore (AES-256-GCM hardware-backed key wrapping SharedPreferences)
 *  2. Hardware Profiler -> ActivityManager RAM, Build.SOC_MODEL, StatFs free disk space
 *  3. Model Downloader -> Screen keep-awake guard during active chunked Range transfers
 *  4. LAN P2P Discovery -> WifiManager.MulticastLock for mDNS (_forgefable._udp.local.)
 */
@TauriPlugin
class ForgeFableMobilePlugin(private val activity: Activity) : Plugin(activity) {
    private val keyAlias = "forge_and_fable_secret_master_key_v1"
    private val prefsName = "forge_and_fable_encrypted_secrets"
    private var multicastLock: WifiManager.MulticastLock? = null
    private var adspLibraryPathConfigured: Boolean = false
    private val artExecutor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "ff-art-worker").apply { isDaemon = true }
    }
    private val artCancelFlag = AtomicBoolean(false)
    private val qnnArtRunner: QnnArtRunner by lazy { QnnArtRunner(activity.applicationContext) }
    private val bgRemover: BgRemover by lazy { BgRemover(activity.applicationContext) }

    init {
        // Configure ADSP_LIBRARY_PATH eagerly before Rust/llama.cpp initializes ggml-hexagon
        // so Qualcomm FastRPC (libcdsprpc.so) can resolve bundled libggml-htp-v*.so skels.
        adspLibraryPathConfigured = configureHexagonAdspLibraryPath()
    }

    private fun configureHexagonAdspLibraryPath(): Boolean {
        val nativeDir = activity.applicationInfo?.nativeLibraryDir.orEmpty()
        val searchPaths = listOf(
            nativeDir,
            "/vendor/lib/rfsa/adsp",
            "/vendor/dsp/cdsp",
            "/system/lib/rfsa/adsp",
            "/system/vendor/lib/rfsa/adsp",
            "/dsp",
        ).filter { it.isNotBlank() }.distinct().joinToString(";")
        return try {
            Os.setenv("ADSP_LIBRARY_PATH", searchPaths, true)
            Os.setenv("DSP_LIBRARY_PATH", searchPaths, true)
            true
        } catch (_: Throwable) {
            false
        }
    }

    private fun probeHexagonRpcAvailable(): Boolean {
        val knownPaths = listOf(
            "/vendor/lib64/libcdsprpc.so",
            "/system/vendor/lib64/libcdsprpc.so",
            "/odm/lib64/libcdsprpc.so",
        )
        if (knownPaths.any { File(it).exists() }) {
            return true
        }
        return try {
            System.loadLibrary("cdsprpc")
            true
        } catch (_: Throwable) {
            false
        }
    }

    private fun probeBundledHexagonSkels(nativeDir: String): Boolean {
        if (nativeDir.isBlank()) return false
        val dir = File(nativeDir)
        if (!dir.isDirectory) return false
        val files = dir.listFiles() ?: return false
        return files.any { f ->
            f.isFile && f.name.startsWith("libggml-htp-v") && f.name.endsWith(".so")
        }
    }

    private fun getOrCreateKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val existing = ks.getKey(keyAlias, null) as? SecretKey
        if (existing != null) return existing

        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        val spec = KeyGenParameterSpec.Builder(
            keyAlias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    private fun storageKey(service: String, key: String): String = "$service::$key"

    @Command
    fun setSecret(invoke: Invoke) {
        val args = invoke.parseArgs(SetSecretArgs::class.java)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = cipher.iv
        val ciphertext = cipher.doFinal(args.value.toByteArray(Charsets.UTF_8))
        val encoded = Base64.encodeToString(iv, Base64.NO_WRAP) + ":" +
            Base64.encodeToString(ciphertext, Base64.NO_WRAP)

        val prefs = activity.getSharedPreferences(prefsName, Context.MODE_PRIVATE)
        prefs.edit().putString(storageKey(args.service, args.key), encoded).apply()
        invoke.resolve(JSObject().put("ok", true))
    }

    @Command
    fun getSecret(invoke: Invoke) {
        val args = invoke.parseArgs(KeyArgs::class.java)
        val prefs = activity.getSharedPreferences(prefsName, Context.MODE_PRIVATE)
        val encoded = prefs.getString(storageKey(args.service, args.key), null)
        if (encoded == null) {
            invoke.resolve(JSObject().put("value", null))
            return
        }
        val parts = encoded.split(":", limit = 2)
        if (parts.size != 2) {
            invoke.reject("corrupt encrypted secret entry")
            return
        }
        val iv = Base64.decode(parts[0], Base64.NO_WRAP)
        val ciphertext = Base64.decode(parts[1], Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(128, iv))
        val plaintext = String(cipher.doFinal(ciphertext), Charsets.UTF_8)
        invoke.resolve(JSObject().put("value", plaintext))
    }

    @Command
    fun deleteSecret(invoke: Invoke) {
        val args = invoke.parseArgs(KeyArgs::class.java)
        val prefs = activity.getSharedPreferences(prefsName, Context.MODE_PRIVATE)
        prefs.edit().remove(storageKey(args.service, args.key)).apply()
        invoke.resolve(JSObject().put("ok", true))
    }

    @Command
    fun getDeviceHardwareInfo(invoke: Invoke) {
        if (!adspLibraryPathConfigured) {
            adspLibraryPathConfigured = configureHexagonAdspLibraryPath()
        }

        val am = activity.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val memInfo = ActivityManager.MemoryInfo()
        am.getMemoryInfo(memInfo)

        val stat = StatFs(activity.filesDir.absolutePath)
        val freeMb = stat.availableBytes / (1024L * 1024L)
        val totalDiskMb = stat.totalBytes / (1024L * 1024L)

        val socManufacturer = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            Build.SOC_MANUFACTURER.orEmpty().trim()
        } else {
            ""
        }
        val socModel = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            Build.SOC_MODEL.orEmpty().trim()
        } else {
            ""
        }
        val socName = if (socModel.isNotBlank()) {
            "$socManufacturer $socModel".trim()
        } else {
            "${Build.HARDWARE} (${Build.SUPPORTED_ABIS.firstOrNull() ?: "arm64-v8a"})"
        }

        val nativeLibDir = activity.applicationInfo?.nativeLibraryDir.orEmpty()
        val hasVulkan = activity.packageManager.hasSystemFeature("android.hardware.vulkan.version")
        val hasHexagonRpc = probeHexagonRpcAvailable()
        val hasHexagonSkels = probeBundledHexagonSkels(nativeLibDir)

        val combinedSoc = "$socManufacturer $socModel ${Build.HARDWARE} ${Build.BOARD}".lowercase()
        val isQualcomm = hasHexagonRpc ||
            combinedSoc.contains("qualcomm") ||
            combinedSoc.contains("qti") ||
            combinedSoc.contains("qcom") ||
            combinedSoc.contains("snapdragon") ||
            Regex("""\bsm[678]\d{3}\b""").containsMatchIn(combinedSoc)
        val isGoogleTensor = combinedSoc.contains("google") ||
            combinedSoc.contains("tensor") ||
            combinedSoc.contains("zuma") ||
            combinedSoc.contains("gs101") ||
            combinedSoc.contains("gs201")
        val isMediaTek = combinedSoc.contains("mediatek") ||
            combinedSoc.contains("dimensity") ||
            Regex("""\bmt6[89]\d{2}\b""").containsMatchIn(combinedSoc)
        val isExynos = combinedSoc.contains("exynos") ||
            combinedSoc.contains("s5e")

        val labelSuffix = socModel.ifBlank { Build.HARDWARE }
        val (npuDetected, npuName) = when {
            isQualcomm -> true to "Qualcomm Hexagon NPU ($labelSuffix)"
            isGoogleTensor -> true to "Google Tensor TPU ($labelSuffix)"
            isMediaTek -> true to "MediaTek APU ($labelSuffix)"
            isExynos -> true to "Samsung Exynos NPU ($labelSuffix)"
            else -> false to null
        }

        val accelerator = when {
            hasHexagonRpc && hasHexagonSkels -> "hexagon_npu"
            hasVulkan -> "vulkan"
            else -> "cpu_fallback"
        }

        val out = JSObject()
        out.put("totalRamMb", memInfo.totalMem / (1024L * 1024L))
        out.put("availableRamMb", memInfo.availMem / (1024L * 1024L))
        out.put("freeDiskMb", freeMb)
        out.put("totalDiskMb", totalDiskMb)
        out.put("socName", socName)
        if (socManufacturer.isNotBlank()) out.put("socManufacturer", socManufacturer)
        if (socModel.isNotBlank()) out.put("socModel", socModel)
        out.put("accelerator", accelerator)
        out.put("osVersion", "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
        out.put("lowMemoryDevice", am.isLowRamDevice)
        out.put("npuDetected", npuDetected)
        if (npuName != null) out.put("npuName", npuName)
        out.put("hasVulkan", hasVulkan)
        out.put("hasHexagonRpc", hasHexagonRpc)
        out.put("hasHexagonSkels", hasHexagonSkels)
        out.put("hexagonAdspPathConfigured", adspLibraryPathConfigured)
        if (nativeLibDir.isNotBlank()) out.put("nativeLibraryDir", nativeLibDir)
        invoke.resolve(out)
    }

    @Command
    fun setDownloadGuard(invoke: Invoke) {
        val args = invoke.parseArgs(DownloadGuardArgs::class.java)
        activity.runOnUiThread {
            if (args.active) {
                activity.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            } else {
                activity.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
        }
        invoke.resolve(JSObject().put("ok", true))
    }

    @Command
    fun setMulticastLock(invoke: Invoke) {
        val args = invoke.parseArgs(MulticastLockArgs::class.java)
        try {
            if (args.enabled) {
                if (multicastLock == null) {
                    val wifi = activity.applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
                    multicastLock = wifi?.createMulticastLock("forge_fable_mdns")?.apply {
                        setReferenceCounted(false)
                    }
                }
                if (multicastLock?.isHeld == false) {
                    multicastLock?.acquire()
                }
            } else {
                if (multicastLock?.isHeld == true) {
                    multicastLock?.release()
                }
            }
            invoke.resolve(JSObject().put("ok", true).put("held", multicastLock?.isHeld == true))
        } catch (e: Exception) {
            invoke.reject("failed to toggle Wi-Fi multicast lock: ${e.message}")
        }
    }

    @Command
    fun probeNativeArt(invoke: Invoke) {
        val args = invoke.parseArgs(ProbeNativeArtArgs::class.java)
        val modelsDir = args.modelsDir.ifBlank { File(activity.filesDir, "models").absolutePath }
        val soc = qnnArtRunner.detectedSocLabel()
        val isFlagship = qnnArtRunner.isFlagshipSnapdragon()
        val packs = qnnArtRunner.probeInstalledPacks(modelsDir)
        val bgPath = bgRemover.resolveModelPath(modelsDir = modelsDir)

        val am = activity.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        val memInfo = ActivityManager.MemoryInfo()
        am.getMemoryInfo(memInfo)

        val packsJson = JSArray()
        packs.forEach { packsJson.put(it) }

        val out = JSObject()
        out.put("qnnHtpReady", isFlagship && packs.isNotEmpty() && probeHexagonRpcAvailable())
        out.put("detectedSoc", soc)
        out.put("installedQnnPacks", packsJson)
        out.put("bgRemoverReady", bgPath != null)
        if (bgPath != null) out.put("bgRemoverPath", bgPath)
        out.put("availableRamMb", memInfo.availMem / (1024L * 1024L))
        invoke.resolve(out)
    }

    @Command
    fun runQnnArt(invoke: Invoke) {
        val args = invoke.parseArgs(RunQnnArtArgs::class.java)
        artCancelFlag.set(false)
        artExecutor.submit {
            try {
                val outPath = qnnArtRunner.generate(
                    kind = args.kind,
                    packDir = args.packDir,
                    prompt = args.prompt,
                    negPrompt = args.negativePrompt,
                    width = args.width,
                    height = args.height,
                    steps = args.steps,
                    seed = args.seed,
                    outputPath = args.outputPath,
                    outputFormat = args.outputFormat,
                    cancelFlag = artCancelFlag,
                )
                invoke.resolve(
                    JSObject()
                        .put("filePath", outPath)
                        .put("backendLabel", "qnn_htp")
                )
            } catch (e: InterruptedException) {
                invoke.reject("[cancelled] ${e.message ?: "QNN art generation cancelled"}")
            } catch (t: Throwable) {
                invoke.reject("QNN art failed: ${t.message ?: t.javaClass.simpleName}")
            }
        }
    }

    @Command
    fun removeBackground(invoke: Invoke) {
        val args = invoke.parseArgs(RemoveBgArgs::class.java)
        artExecutor.submit {
            try {
                val outPath = bgRemover.removeBackground(
                    inputPath = args.inputPath,
                    outputPath = args.outputPath,
                    modelPath = args.modelPath,
                    releaseAfter = args.releaseAfter,
                )
                invoke.resolve(
                    JSObject()
                        .put("filePath", outPath)
                        .put("cutoutApplied", true)
                )
            } catch (t: Throwable) {
                invoke.reject("Background removal failed: ${t.message ?: t.javaClass.simpleName}")
            }
        }
    }

    @Command
    fun cancelNativeArt(invoke: Invoke) {
        artCancelFlag.set(true)
        invoke.resolve(JSObject().put("ok", true))
    }
}
