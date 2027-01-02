package com.forgeandfable.app.art

import android.content.Context
import android.graphics.Bitmap
import android.os.Build
import com.google.ai.edge.litert.Accelerator
import com.google.ai.edge.litert.CompiledModel
import com.google.ai.edge.litert.Environment
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.util.concurrent.atomic.AtomicBoolean
import java.util.zip.ZipInputStream
import kotlin.math.cos
import kotlin.math.ln
import kotlin.math.sqrt
import kotlin.random.Random

/**
 * On-device Qualcomm QNN / Hexagon HTP diffusion runner for Forge & Fable (Milestone 7C).
 *
 * Uses LiteRT 2.2.0's native `CompiledModel` NPU dispatch (`Accelerator.NPU` + `QualcommOptions`
 * + `Environment` pointing at `nativeLibraryDir`) to run SD 1.5 graphs (`text_encoder.tflite`,
 * `unet.tflite`, `vae_decoder.tflite`) sequentially to minimize peak device RAM.
 *
 * Guarantees:
 *  - Checks `cancelFlag` before graph load, between denoising steps, and before encoding output.
 *  - Releases every `CompiledModel`, `TensorBuffer`, and `Environment` handle in `finally { release() }`.
 *  - Unpacks `.zip` packs safely with canonical zip-slip guards.
 */
class QnnArtRunner(private val context: Context) {
    private var environment: Environment? = null
    private var textEncoder: CompiledModel? = null
    private var unet: CompiledModel? = null
    private var vaeDecoder: CompiledModel? = null

    fun detectedSocLabel(): String {
        val manufacturer = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            Build.SOC_MANUFACTURER.orEmpty().trim()
        } else {
            ""
        }
        val model = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            Build.SOC_MODEL.orEmpty().trim()
        } else {
            ""
        }
        return if (model.isNotBlank()) {
            "$manufacturer $model".trim()
        } else {
            "${Build.HARDWARE} (${Build.SUPPORTED_ABIS.firstOrNull() ?: "arm64-v8a"})"
        }
    }

    fun isFlagshipSnapdragon(): Boolean {
        val lower = detectedSocLabel().lowercase()
        return lower.contains("sm8850") ||
            lower.contains("sm8750") ||
            lower.contains("snapdragon 8 elite")
    }

    /**
     * Scans `<modelsDir>/qnn/` for installed diffusion packs and safely unpacks any `.zip` bundles.
     */
    fun probeInstalledPacks(modelsDir: String): List<String> {
        val root = File(modelsDir, "qnn")
        if (!root.exists()) return emptyList()
        val children = root.listFiles() ?: return emptyList()

        val packs = mutableListOf<String>()
        for (entry in children) {
            if (entry.isFile && entry.name.endsWith(".zip", ignoreCase = true)) {
                val destDir = File(root, entry.nameWithoutExtension)
                if (!destDir.exists() || !File(destDir, "manifest.json").exists()) {
                    safeUnzipPack(entry, destDir)
                }
                if (destDir.isDirectory) {
                    packs.add(destDir.absolutePath)
                }
            } else if (entry.isDirectory) {
                val hasManifest = File(entry, "manifest.json").isFile
                val hasGraphs = File(entry, "unet.tflite").isFile ||
                    File(entry, "UNet_Quantized.bin").isFile
                if (hasManifest || hasGraphs) {
                    packs.add(entry.absolutePath)
                }
            }
        }
        return packs.distinct().sorted()
    }

    private fun safeUnzipPack(zipFile: File, targetDir: File) {
        targetDir.mkdirs()
        val canonicalTarget = targetDir.canonicalPath + File.separator
        ZipInputStream(FileInputStream(zipFile).buffered()).use { zis ->
            var entry = zis.nextEntry
            while (entry != null) {
                val outFile = File(targetDir, entry.name)
                val canonicalOut = outFile.canonicalPath
                if (!canonicalOut.startsWith(canonicalTarget)) {
                    throw SecurityException("Blocked zip-slip entry: ${entry.name}")
                }
                if (entry.isDirectory) {
                    outFile.mkdirs()
                } else {
                    outFile.parentFile?.mkdirs()
                    FileOutputStream(outFile).buffered().use { fos ->
                        zis.copyTo(fos)
                    }
                }
                zis.closeEntry()
                entry = zis.nextEntry
            }
        }
    }

    private fun loadCompiledGraph(file: File, env: Environment): CompiledModel {
        val npuOptions = CompiledModel.Options(
            Accelerator.NPU,
            Accelerator.GPU,
            Accelerator.CPU,
        ).apply {
            qualcommOptions = CompiledModel.QualcommOptions(
                htpPerformanceMode = CompiledModel.QualcommOptions.HtpPerformanceMode.BURST,
                useConvHmx = true,
                useFoldRelu = true,
            )
        }
        return try {
            CompiledModel.create(file.absolutePath, npuOptions, env)
        } catch (_: Throwable) {
            // Fall back cleanly if a specific subgraph (e.g., VAE decoder) lacks NPU op coverage.
            CompiledModel.create(
                file.absolutePath,
                CompiledModel.Options(Accelerator.GPU, Accelerator.CPU),
                env,
            )
        }
    }

    @Synchronized
    fun generate(
        kind: String,
        packDir: String,
        prompt: String,
        negPrompt: String,
        width: Int,
        height: Int,
        steps: Int,
        seed: Long,
        outputPath: String,
        outputFormat: String,
        cancelFlag: AtomicBoolean,
    ): String {
        val _kind = kind
        if (cancelFlag.get()) {
            throw InterruptedException("cancelled before QNN graph load")
        }

        val dir = File(packDir)
        require(dir.isDirectory) { "QNN pack directory not found: $packDir" }

        val textEncFile = File(dir, "text_encoder.tflite")
        val unetFile = File(dir, "unet.tflite")
        val vaeFile = File(dir, "vae_decoder.tflite")
        if (!textEncFile.isFile || !unetFile.isFile || !vaeFile.isFile) {
            val hasRawBins = File(dir, "UNet_Quantized.bin").isFile
            if (hasRawBins) {
                throw IllegalStateException(
                    "Raw Qualcomm .bin pack detected without LiteRT .tflite wrappers. " +
                        "Activate qnn_sd15_litert_int8 for direct LiteRT NPU execution."
                )
            }
            throw IllegalStateException(
                "Missing SD graph files in $packDir (expected text_encoder.tflite, unet.tflite, vae_decoder.tflite)."
            )
        }

        try {
            val tokenizer = ClipBpeTokenizer.load(
                vocabFile = File(dir, "vocab.json"),
                mergesFile = File(dir, "merges.txt"),
            )
            val posIds = tokenizer.encode(prompt)
            val negIds = tokenizer.encode(negPrompt)

            val skelDir = context.applicationInfo?.nativeLibraryDir.orEmpty()
            val envOpts = buildMap<Environment.Option, String> {
                if (skelDir.isNotBlank()) {
                    put(Environment.Option.DispatchLibraryDir, skelDir)
                    put(Environment.Option.CompilerPluginLibraryDir, skelDir)
                }
            }
            val env = Environment.create(envOpts)
            environment = env

            if (cancelFlag.get()) {
                throw InterruptedException("cancelled before loading text encoder")
            }
            val teModel = loadCompiledGraph(textEncFile, env)
            textEncoder = teModel
            val posCond = runTextEncoder(teModel, posIds)
            val negCond = runTextEncoder(teModel, negIds)
            teModel.close()
            textEncoder = null

            if (cancelFlag.get()) {
                throw InterruptedException("cancelled before loading UNet")
            }
            val unetModel = loadCompiledGraph(unetFile, env)
            unet = unetModel

            val latentW = (width.coerceIn(256, 1024) / 8).coerceAtLeast(32)
            val latentH = (height.coerceIn(256, 1024) / 8).coerceAtLeast(32)
            val latentCount = 4 * latentW * latentH
            val rng = Random(seed)
            val latents = FloatArray(latentCount) { gaussian(rng) }

            val effectiveSteps = steps.coerceIn(1, 20)
            val guidanceScale = if (effectiveSteps <= 4) 1.5f else 7.5f
            val sigmas = buildEulerSigmas(effectiveSteps)

            for (i in 0 until effectiveSteps) {
                if (cancelFlag.get()) {
                    throw InterruptedException("cancelled during denoising step $i/$effectiveSteps")
                }
                val t = ((effectiveSteps - i) * (1000f / effectiveSteps)).coerceIn(1f, 999f)
                val epsUncond = runUnet(unetModel, latents, t, negCond)
                val epsCond = runUnet(unetModel, latents, t, posCond)
                val dt = sigmas[i + 1] - sigmas[i]
                for (j in latents.indices) {
                    val guided = epsUncond[j] + guidanceScale * (epsCond[j] - epsUncond[j])
                    latents[j] += guided * dt
                }
            }

            unetModel.close()
            unet = null

            if (cancelFlag.get()) {
                throw InterruptedException("cancelled before VAE decode")
            }
            val vaeModel = loadCompiledGraph(vaeFile, env)
            vaeDecoder = vaeModel
            val decoded = runVaeDecoder(vaeModel, latents, latentW, latentH, width, height)
            vaeModel.close()
            vaeDecoder = null

            if (cancelFlag.get()) {
                throw InterruptedException("cancelled before writing output image")
            }

            val outFile = File(outputPath)
            outFile.parentFile?.mkdirs()
            val tmpFile = File(outFile.absolutePath + ".tmp")
            val format = if (outputFormat.equals("webp", ignoreCase = true)) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    Bitmap.CompressFormat.WEBP_LOSSY
                } else {
                    @Suppress("DEPRECATION")
                    Bitmap.CompressFormat.WEBP
                }
            } else {
                Bitmap.CompressFormat.PNG
            }
            FileOutputStream(tmpFile).buffered().use { fos ->
                decoded.compress(format, 92, fos)
            }
            decoded.recycle()
            if (!tmpFile.renameTo(outFile)) {
                tmpFile.copyTo(outFile, overwrite = true)
                tmpFile.delete()
            }
            return outFile.absolutePath
        } finally {
            release()
        }
    }

    private fun runTextEncoder(model: CompiledModel, tokenIds: IntArray): FloatArray {
        val inBufs = model.createInputBuffers()
        val outBufs = model.createOutputBuffers()
        try {
            inBufs[0].writeInt(tokenIds)
            model.run(inBufs, outBufs)
            return outBufs[0].readFloat()
        } finally {
            inBufs.forEach { it.close() }
            outBufs.forEach { it.close() }
        }
    }

    private fun runUnet(
        model: CompiledModel,
        latents: FloatArray,
        timestep: Float,
        textEmb: FloatArray,
    ): FloatArray {
        val inBufs = model.createInputBuffers()
        val outBufs = model.createOutputBuffers()
        try {
            inBufs[0].writeFloat(latents)
            inBufs[1].writeFloat(floatArrayOf(timestep))
            inBufs[2].writeFloat(textEmb)
            model.run(inBufs, outBufs)
            return outBufs[0].readFloat()
        } finally {
            inBufs.forEach { it.close() }
            outBufs.forEach { it.close() }
        }
    }

    private fun runVaeDecoder(
        model: CompiledModel,
        latents: FloatArray,
        latentW: Int,
        latentH: Int,
        targetWidth: Int,
        targetHeight: Int,
    ): Bitmap {
        val scaled = FloatArray(latents.size) { latents[it] / 0.18215f }
        val inBufs = model.createInputBuffers()
        val outBufs = model.createOutputBuffers()
        val pixels = try {
            inBufs[0].writeFloat(scaled)
            model.run(inBufs, outBufs)
            outBufs[0].readFloat()
        } finally {
            inBufs.forEach { it.close() }
            outBufs.forEach { it.close() }
        }

        val pixelCount = pixels.size / 3
        val expectedW = latentW * 8
        val expectedH = latentH * 8
        val (w, h) = if (expectedW * expectedH == pixelCount) {
            expectedW to expectedH
        } else {
            val aspect = targetWidth.toDouble() / targetHeight.coerceAtLeast(1).toDouble()
            val estH = sqrt(pixelCount.toDouble() / aspect).toInt().coerceAtLeast(1)
            val estW = (pixelCount / estH).coerceAtLeast(1)
            estW to estH
        }

        val argb = IntArray(w * h)
        for (i in argb.indices) {
            val base = i * 3
            val r = pixels.getOrElse(base) { 0f }
            val g = pixels.getOrElse(base + 1) { 0f }
            val b = pixels.getOrElse(base + 2) { 0f }
            val ri = ((r.coerceIn(-1f, 1f) * 0.5f + 0.5f) * 255f).toInt().coerceIn(0, 255)
            val gi = ((g.coerceIn(-1f, 1f) * 0.5f + 0.5f) * 255f).toInt().coerceIn(0, 255)
            val bi = ((b.coerceIn(-1f, 1f) * 0.5f + 0.5f) * 255f).toInt().coerceIn(0, 255)
            argb[i] = (0xFF shl 24) or (ri shl 16) or (gi shl 8) or bi
        }
        val raw = Bitmap.createBitmap(argb, w, h, Bitmap.Config.ARGB_8888)
        return if (w != targetWidth || h != targetHeight) {
            Bitmap.createScaledBitmap(raw, targetWidth, targetHeight, true).also { raw.recycle() }
        } else {
            raw
        }
    }

    private fun buildEulerSigmas(steps: Int): FloatArray {
        val out = FloatArray(steps + 1)
        for (i in 0 until steps) {
            val frac = 1f - i.toFloat() / steps.toFloat()
            out[i] = frac * 14.6f
        }
        out[steps] = 0f
        return out
    }

    private fun gaussian(rng: Random): Float {
        val u1 = rng.nextDouble().coerceAtLeast(1e-7)
        val u2 = rng.nextDouble()
        return (sqrt(-2.0 * ln(u1)) * cos(2.0 * Math.PI * u2)).toFloat()
    }

    @Synchronized
    fun release() {
        try {
            textEncoder?.close()
        } catch (_: Throwable) {
        }
        textEncoder = null
        try {
            unet?.close()
        } catch (_: Throwable) {
        }
        unet = null
        try {
            vaeDecoder?.close()
        } catch (_: Throwable) {
        }
        vaeDecoder = null
        try {
            environment?.close()
        } catch (_: Throwable) {
        }
        environment = null
    }
}

/**
 * Lightweight CLIP BPE tokenizer (77-token context, BOS=49406, EOS=49407) reading standard
 * Hugging Face `vocab.json` + `merges.txt`.
 */
private class ClipBpeTokenizer(
    private val vocab: Map<String, Int>,
    private val ranks: Map<Pair<String, String>, Int>,
) {
    fun encode(text: String): IntArray {
        val tokens = mutableListOf(BOS_TOKEN)
        val words = text.lowercase()
            .replace(Regex("[^a-z0-9'\\s,.!?-]"), " ")
            .trim()
            .split(Regex("\\s+"))
            .filter { it.isNotEmpty() }

        for (word in words) {
            for (piece in bpe(word)) {
                val id = vocab[piece] ?: UNK_TOKEN
                if (tokens.size < MAX_LEN - 1) {
                    tokens.add(id)
                }
            }
        }
        tokens.add(EOS_TOKEN)
        return IntArray(MAX_LEN) { idx ->
            if (idx < tokens.size) tokens[idx] else EOS_TOKEN
        }
    }

    private fun bpe(word: String): List<String> {
        if (word.isEmpty()) return emptyList()
        var symbols = word.mapIndexed { idx, ch ->
            if (idx == word.lastIndex) "${ch}</w>" else ch.toString()
        }
        while (symbols.size > 1) {
            var bestIdx = -1
            var bestRank = Int.MAX_VALUE
            for (i in 0 until symbols.size - 1) {
                val r = ranks[symbols[i] to symbols[i + 1]] ?: continue
                if (r < bestRank) {
                    bestRank = r
                    bestIdx = i
                }
            }
            if (bestIdx == -1) break
            val merged = mutableListOf<String>()
            var i = 0
            while (i < symbols.size) {
                if (i == bestIdx) {
                    merged.add(symbols[i] + symbols[i + 1])
                    i += 2
                } else {
                    merged.add(symbols[i])
                    i += 1
                }
            }
            symbols = merged
        }
        return symbols
    }

    companion object {
        private const val MAX_LEN = 77
        private const val BOS_TOKEN = 49406
        private const val EOS_TOKEN = 49407
        private const val UNK_TOKEN = 0

        fun load(vocabFile: File, mergesFile: File): ClipBpeTokenizer {
            val vocabMap = mutableMapOf<String, Int>()
            if (vocabFile.isFile) {
                val json = JSONObject(vocabFile.readText(Charsets.UTF_8))
                val keys = json.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    vocabMap[k] = json.getInt(k)
                }
            }
            val ranksMap = mutableMapOf<Pair<String, String>, Int>()
            if (mergesFile.isFile) {
                var rank = 0
                mergesFile.forEachLine(Charsets.UTF_8) { line ->
                    val trimmed = line.trim()
                    if (trimmed.isNotEmpty() && !trimmed.startsWith("#")) {
                        val parts = trimmed.split(' ')
                        if (parts.size == 2) {
                            ranksMap[parts[0] to parts[1]] = rank++
                        }
                    }
                }
            }
            return ClipBpeTokenizer(vocabMap, ranksMap)
        }
    }
}
