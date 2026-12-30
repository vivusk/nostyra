package com.nostyra.launcher

import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin

/** Closer than this, in dp, a control goes to the line. */
private const val SNAP_REACH = 6f
/** Layouts put controls side by side; so much, in dp, is rounding. */
private const val SLACK = .5f
private const val SEARCH_STEP = 4f
/** So far, in dp, a control goes along its line to a free place, before any other place counts. */
private const val ALONG_LINE = 72f

private val AROUND = List(32) { step -> cos(step * PI / 16).toFloat() to sin(step * PI / 16).toFloat() }

/** What a control takes up: a box with rounded corners. A round button is all corner. */
internal data class Solid(val box: Box, val corner: Float) {
    private fun at(x: Float, y: Float, window: Box) = copy(box = box.movedTo(x, y, window))

    fun clashes(other: Solid, density: Float): Boolean {
        val both = corner + other.corner
        val x = maxOf(0f, maxOf(box.left - other.box.right, other.box.left - box.right) + both)
        val y = maxOf(0f, maxOf(box.top - other.box.bottom, other.box.top - box.bottom) + both)
        return hypot(x, y) < both - SLACK * density
    }

    /**
     * The free place closest to this one; null: there is none. [onColumn], [onRow]: it lies on a line
     * that it should not leave.
     */
    fun freeBeside(others: List<Solid>, window: Box, density: Float, onColumn: Boolean = false, onRow: Boolean = false): Box? {
        fun isFree(solid: Solid) = others.none { solid.clashes(it, density) }
        if (isFree(this)) return box
        fun search(limit: Float, directions: List<Pair<Float, Float>>): Box? {
            var radius = SEARCH_STEP * density
            while (radius <= limit) {
                directions.map { (x, y) -> at(box.left + x * radius, box.top + y * radius, window) }.filter(::isFree)
                    .minByOrNull { hypot(it.box.left - box.left, it.box.top - box.top) }?.let { return it.box }
                radius += SEARCH_STEP * density
            }
            return null
        }
        val line = (if (onRow) listOf(-1f to 0f, 1f to 0f) else emptyList()) +
            (if (onColumn) listOf(0f to -1f, 0f to 1f) else emptyList())
        var free = search(ALONG_LINE * density, line) ?: search(hypot(window.width, window.height), AROUND) ?: return null
        // Up to the edge of what is in the way.
        var taken = box
        repeat(6) {
            val middle = at((free.left + taken.left) / 2, (free.top + taken.top) / 2, window)
            if (isFree(middle)) free = middle.box else taken = middle.box
        }
        return free
    }

    /**
     * Where a finger puts this control: in line with others if it is close to that, and never on them.
     * Null: there is no room.
     */
    fun placedBeside(others: List<Solid>, window: Box, density: Float): Box? {
        val boxes = others.map { it.box }
        val target = box.alignedWith(boxes, window, density)
        val guides = snapGuides(target, boxes, window, density)
        return copy(box = target).freeBeside(others, window, density, guides.any { it.vertical }, guides.any { !it.vertical })
    }

    companion object {
        fun of(control: PadControl, shape: PadShape?, box: Box, density: Float): Solid {
            val side = minOf(box.width, box.height)
            return Solid(box, when {
                control == PadControl.STICK_L || control == PadControl.STICK_R || shape == PadShape.ROUND -> side / 2
                // Nothing is drawn in its corners.
                control == PadControl.DPAD -> side / 4
                else -> minOf(8 * density, side / 2)
            })
        }
    }
}

/** A line that shows with what a control is aligned. */
internal data class SnapGuide(val vertical: Boolean, val at: Float, val from: Float, val to: Float)

private val Box.middleX get() = (left + right) / 2
private val Box.middleY get() = (top + bottom) / 2

/** In line with the middle of another control or of the window, if that is close. */
internal fun Box.alignedWith(others: List<Box>, window: Box, density: Float): Box {
    fun shift(middle: Float, lines: List<Float>) =
        lines.map { it - middle }.filter { abs(it) <= SNAP_REACH * density }.minByOrNull { abs(it) } ?: 0f
    val lines = others + window
    return movedTo(left + shift(middleX, lines.map { it.middleX }), top + shift(middleY, lines.map { it.middleY }), window)
}

/** The lines on which [box] lies. */
internal fun snapGuides(box: Box, others: List<Box>, window: Box, density: Float): List<SnapGuide> {
    fun same(a: Float, b: Float) = abs(a - b) < SLACK * density
    val inColumn = (others + window).filter { same(it.middleX, box.middleX) }
    val inRow = (others + window).filter { same(it.middleY, box.middleY) }
    return listOfNotNull(
        inColumn.takeIf { it.isNotEmpty() }?.plus(box)
            ?.let { all -> SnapGuide(true, box.middleX, all.minOf { it.top }, all.maxOf { it.bottom }) },
        inRow.takeIf { it.isNotEmpty() }?.plus(box)
            ?.let { all -> SnapGuide(false, box.middleY, all.minOf { it.left }, all.maxOf { it.right }) },
    )
}
