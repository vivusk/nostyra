package com.nostyra.launcher

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Rect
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
        val screens: List<RectF>,
    )

    private val pending = ArrayBlockingQueue<Picture>(1)
    private val worker = Thread(::present, "nostyra-video").apply { start() }

    fun submit(
        surface: SurfaceHolder, pixels: IntArray, width: Int, height: Int, fillHeight: Boolean,
        displayAspect: Float? = null, screens: List<RectF> = emptyList(),
    ) {
        if (width <= 0 || height <= 0 || pixels.size != width * height) return
        val picture = Picture(surface, pixels, width, height, fillHeight, displayAspect, screens)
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
            if (picture.screens.isNotEmpty()) {
                drawScreens(canvas, picture, bitmap)
                return
            }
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

    /** The screens lie below each other in the picture, and anywhere on the display. */
    private fun drawScreens(canvas: Canvas, picture: Picture, bitmap: Bitmap) {
        canvas.drawColor(PadStyle.SCREEN)
        val height = picture.height / picture.screens.size
        picture.screens.forEachIndexed { index, screen ->
            val part = Rect(0, index * height, picture.width, (index + 1) * height)
            canvas.drawBitmap(bitmap, part, screen, null)
        }
    }
}
