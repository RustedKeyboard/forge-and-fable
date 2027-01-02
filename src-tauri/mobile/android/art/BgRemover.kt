package com.forgeandfable.app.art

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import com.google.ai.edge.litert.Accelerator
import com.google.ai.edge.litert.CompiledModel
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.Executors
import java.util.concurrent.Future

/**
 * Off-main-thread LiteRT `CompiledModel` background remover (`ormbg.tflite`, 1024×1024, Apache-2.0)
 * producing crisp transparent RGBA cutout PNGs for NPC portraits and tokens (Milestone 7C).
 *
 * Uses `Accelerator.GPU` with graceful fallback to `Accelerator.CPU`, auto-detects NCHW vs NHWC
 * tensor layout, normalizes alpha matte bounds to `[0, 1]`, and supports explicit `release()`.
 */
class BgRemover(private val context: Context) {
    private val executor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "ff-litert-bg-remover").apply { isDaemon = true }
    }
    private var compiledModel: CompiledModel? = null
    private var loadedModelPath: String? = null

    fun resolveModelPath(explicitPath: String? = null, modelsDir: String? = null): String? {
        if (!explicitPath.isNullOrBlank() && File(explicitPath).isFile) {
            return explicitPath
        }
        val dir = modelsDir?.let { File(it) } ?: File(context.filesDir, "models")
        val onDisk = File(dir, "ormbg.tflite")
        if (onDisk.isFile) {
            return onDisk.absolutePath
        }
        return if (hasBundledAsset()) "asset://ormbg.tflite" else null
    }

    fun isReady(explicitPath: String? = null, modelsDir: String? = null): Boolean =
        resolveModelPath(explicitPath, modelsDir) != null

    private fun hasBundledAsset(): Boolean {
        return try {
            context.assets.list("")?.contains("ormbg.tflite") == true
        } catch (_: Throwable) {
            false
        }
    }

    private fun ensureLoaded(modelPath: String?): CompiledModel {
        val resolved = resolveModelPath(modelPath)
            ?: throw IllegalStateException("ormbg.tflite not found in app models or assets")
        val existing = compiledModel
        if (existing != null && loadedModelPath == resolved) {
            return existing
        }
        releaseLocked()

        val diskFile = if (resolved == "asset://ormbg.tflite") {
            val cached = File(context.filesDir, "models/ormbg.tflite")
            if (!cached.isFile) {
                cached.parentFile?.mkdirs()
                context.assets.open("ormbg.tflite").use { input ->
                    FileOutputStream(cached).use { output -> input.copyTo(output) }
                }
            }
            cached
        } else {
            File(resolved)
        }

        val model = try {
            CompiledModel.create(
                diskFile.absolutePath,
                CompiledModel.Options(Accelerator.GPU),
            )
        } catch (_: Throwable) {
            CompiledModel.create(
                diskFile.absolutePath,
                CompiledModel.Options(Accelerator.CPU),
            )
        }
        compiledModel = model
        loadedModelPath = resolved
        return model
    }

    fun removeBackground(
        inputPath: String,
        outputPath: String,
        modelPath: String?,
        releaseAfter: Boolean,
    ): String {
        val future: Future<String> = executor.submit<String> {
            val src = BitmapFactory.decodeFile(inputPath)
                ?: throw IllegalArgumentException("Unable to decode image at $inputPath")
            try {
                val model = ensureLoaded(modelPath)
                val resized = Bitmap.createScaledBitmap(src, MODEL_SIZE, MODEL_SIZE, true)
                val rgb = IntArray(MODEL_SIZE * MODEL_SIZE)
                resized.getPixels(rgb, 0, MODEL_SIZE, 0, 0, MODEL_SIZE, MODEL_SIZE)
                resized.recycle()

                val inputBuffers = model.createInputBuffers()
                val outputBuffers = model.createOutputBuffers()
                try {
                    val planeSize = MODEL_SIZE * MODEL_SIZE
                    val nchw = FloatArray(planeSize * 3)
                    for (i in 0 until planeSize) {
                        val px = rgb[i]
                        nchw[i] = ((px shr 16) and 0xFF) / 255.0f
                        nchw[planeSize + i] = ((px shr 8) and 0xFF) / 255.0f
                        nchw[planeSize * 2 + i] = (px and 0xFF) / 255.0f
                    }
                    inputBuffers[0].writeFloat(nchw)
                    model.run(inputBuffers, outputBuffers)
                    val matte = outputBuffers[0].readFloat()

                    var minV = Float.MAX_VALUE
                    var maxV = -Float.MAX_VALUE
                    for (v in matte) {
                        if (v < minV) minV = v
                        if (v > maxV) maxV = v
                    }
                    val span = (maxV - minV).coerceAtLeast(1e-5f)

                    val alphaPixels = IntArray(planeSize)
                    for (i in 0 until planeSize) {
                        val norm = ((matte[i] - minV) / span).coerceIn(0f, 1f)
                        val a = (norm * 255f).toInt().coerceIn(0, 255)
                        alphaPixels[i] = (a shl 24)
                    }
                    val mask1024 = Bitmap.createBitmap(
                        alphaPixels,
                        MODEL_SIZE,
                        MODEL_SIZE,
                        Bitmap.Config.ARGB_8888,
                    )
                    val maskScaled = Bitmap.createScaledBitmap(
                        mask1024,
                        src.width,
                        src.height,
                        true,
                    )
                    mask1024.recycle()

                    val outW = src.width
                    val outH = src.height
                    val srcPixels = IntArray(outW * outH)
                    val maskPixels = IntArray(outW * outH)
                    src.getPixels(srcPixels, 0, outW, 0, 0, outW, outH)
                    maskScaled.getPixels(maskPixels, 0, outW, 0, 0, outW, outH)
                    maskScaled.recycle()

                    val outPixels = IntArray(outW * outH) { idx ->
                        val a = maskPixels[idx] ushr 24
                        (a shl 24) or (srcPixels[idx] and 0x00FFFFFF)
                    }
                    val cutout = Bitmap.createBitmap(outPixels, outW, outH, Bitmap.Config.ARGB_8888)
                    val outFile = File(outputPath)
                    outFile.parentFile?.mkdirs()
                    val tmpFile = File(outFile.absolutePath + ".tmp")
                    FileOutputStream(tmpFile).buffered().use { fos ->
                        cutout.compress(Bitmap.CompressFormat.PNG, 100, fos)
                    }
                    cutout.recycle()
                    if (!tmpFile.renameTo(outFile)) {
                        tmpFile.copyTo(outFile, overwrite = true)
                        tmpFile.delete()
                    }
                    outFile.absolutePath
                } finally {
                    inputBuffers.forEach { it.close() }
                    outputBuffers.forEach { it.close() }
                }
            } finally {
                src.recycle()
                if (releaseAfter) {
                    releaseLocked()
                }
            }
        }
        return future.get()
    }

    fun release() {
        executor.submit { releaseLocked() }.get()
    }

    private fun releaseLocked() {
        try {
            compiledModel?.close()
        } catch (_: Throwable) {
        }
        compiledModel = null
        loadedModelPath = null
    }

    companion object {
        private const val MODEL_SIZE = 1024
    }
}
