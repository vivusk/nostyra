package com.nostyra.launcher

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.RectF
import android.util.Log
import android.view.SurfaceHolder
import java.util.concurrent.ArrayBlockingQueue

internal fun gameFrameBounds(
    frameWidth: Int,
    frameHeight: Int,
    viewWidth: Int,
    viewHeight: Int,
    fillHeight: Boolean,
    displayAspect: Float? = null,
): RectF {
    val displayWidth = displayAspect?.let { frameHeight * it } ?: frameWidth.toFloat()
    val heightScale = viewHeight.toFloat() / frameHeight
    val scale = if (fillHeight) heightScale else minOf(viewWidth / displayWidth, heightScale)
    val width = displayWidth * scale
    val height = frameHeight * scale
    return RectF(
        (viewWidth - width) / 2, (viewHeight - height) / 2,
        (viewWidth + width) / 2, (viewHeight + height) / 2
    )
}

/** Keeps one pending picture so the core never has to wait for the display. */
internal class GameFramePresenter : AutoCloseable {
    private data class Picture(
        val surface: SurfaceHolder,
        val pixels: IntArray,
        val width: Int,
        val height: Int,
        val fillHeight: Boolean,
        val displayAspect: Float?,
    )

    private val pending = ArrayBlockingQueue<Picture>(1)
    private val worker = Thread(::present, "nostyra-video").apply { start() }

    fun submit(
        surface: SurfaceHolder, pixels: IntArray, width: Int, height: Int, fillHeight: Boolean,
        displayAspect: Float? = null,
    ) {
        if (width <= 0 || height <= 0 || pixels.size != width * height) return
        val picture = Picture(surface, pixels, width, height, fillHeight, displayAspect)
        if (!pending.offer(picture)) {
            pending.poll()
            pending.offer(picture)
        }
    }

    fun discard() = pending.clear()

    override fun close() {
        worker.interrupt()
        discard()
    }

    private fun present() {
        var bitmap: Bitmap? = null
        try {
            while (!Thread.currentThread().isInterrupted) {
                val picture = pending.take()
                if (!picture.surface.surface.isValid) continue
                val previous = bitmap
                val image = if (previous != null && previous.width == picture.width && previous.height == picture.height) {
                    previous
                } else {
                    previous?.recycle()
                    Bitmap.createBitmap(picture.width, picture.height, Bitmap.Config.ARGB_8888).also { bitmap = it }
                }
                image.setPixels(picture.pixels, 0, picture.width, 0, 0, picture.width, picture.height)
                try {
                    draw(picture, image)
                } catch (error: IllegalArgumentException) {
                    Log.w("NostyraVideo", "Surface changed while presenting", error)
                }
            }
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        } finally {
            bitmap?.recycle()
        }
    }

    private fun draw(picture: Picture, bitmap: Bitmap) {
        val canvas = picture.surface.lockCanvas() ?: return
        try {
            canvas.drawColor(Color.BLACK)
            val bounds = gameFrameBounds(
                picture.width, picture.height, canvas.width, canvas.height,
                picture.fillHeight, picture.displayAspect,
            )
            canvas.drawBitmap(bitmap, null, bounds, null)
        } finally {
            picture.surface.unlockCanvasAndPost(canvas)
        }
    }
}
