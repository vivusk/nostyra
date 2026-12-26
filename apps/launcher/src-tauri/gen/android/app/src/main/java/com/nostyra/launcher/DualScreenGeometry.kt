package com.nostyra.launcher

/** How the two screens of a Nintendo DS share the display. */
internal enum class ScreenView {
    EQUAL,
    /** Both at the full width, with small buttons. */
    FULL,
    LOWER_LARGE, UPPER_LARGE;

    fun next(portrait: Boolean): ScreenView {
        val order = order(portrait)
        return order[(order.indexOf(this) + 1) % order.size]
    }

    companion object {
        fun order(portrait: Boolean) = if (portrait) listOf(EQUAL, FULL) else listOf(EQUAL, LOWER_LARGE, UPPER_LARGE)
        fun stored(name: String?, portrait: Boolean) = order(portrait).firstOrNull { it.name == name } ?: EQUAL
    }
}

internal const val DUAL_PORTRAIT_HEIGHT = 222f
internal const val DUAL_FULL_HEIGHT = 170f
private const val SCREEN_ASPECT = 4f / 3f
/** The buttons keep at least this share of the height above them for the screens. */
private const val MIN_SCREENS_SHARE = 1f / 3f
private const val LARGE_SCREEN_SHARE = .675f
/** A rail takes this share of the width, within these dp. */
private const val DUAL_RAIL_SHARE = .194f
private const val DUAL_RAIL_MIN = 153f
private const val DUAL_RAIL_MAX = 169.2f
private const val DUAL_RAIL_TABLET = 180f
/** Displays closer to a square than this have no room for rails beside two screens. */
private const val SQUARE_ASPECT = 1.3f

/** Whether the controls go below the picture instead of beside it. */
internal fun controlsBelow(kind: PadKind, width: Int, height: Int) =
    width <= height || kind == PadKind.DS && width < height * SQUARE_ASPECT

/** Upper and lower screen in an area, in its middle from left to right and at its top. */
private fun dualScreens(area: Box, view: ScreenView, beside: Boolean): List<Box> {
    fun screen(left: Float, top: Float, width: Float) = Box(left, top, left + width, top + width / SCREEN_ASPECT)
    if (!beside) {
        val width = minOf(area.width, area.height / 2 * SCREEN_ASPECT)
        val left = area.left + (area.width - width) / 2
        val upper = screen(left, area.top, width)
        return listOf(upper, screen(left, upper.bottom, width))
    }
    val widest = area.height * SCREEN_ASPECT
    if (view != ScreenView.LOWER_LARGE && view != ScreenView.UPPER_LARGE) {
        val width = minOf(area.width / 2, widest)
        val middle = area.left + area.width / 2
        return listOf(screen(middle - width, area.top, width), screen(middle, area.top, width))
    }
    val large = minOf(area.width * LARGE_SCREEN_SHARE, widest)
    val small = minOf(area.width - large, large)
    val left = area.left + (area.width - large - small) / 2
    val screens = listOf(screen(left, area.top, large), screen(left + large, area.top, small))
    return if (view == ScreenView.UPPER_LARGE) screens else screens.reversed()
}

private fun union(boxes: List<Box>) = Box(
    boxes.minOf { it.left }, boxes.minOf { it.top }, boxes.maxOf { it.right }, boxes.maxOf { it.bottom },
)

/** Two screens, a toolbar and the pad under each other. [beside]: the screens side by side. */
internal fun dualFrameAbovePad(
    width: Int, height: Int, safe: Box, density: Float, view: ScreenView, beside: Boolean,
): ScreenFrame {
    val content = contentBox(width, height, safe)
    val toolbarHeight = minOf(TOOLBAR_HEIGHT * density, content.height)
    val gap = minOf(TOOLBAR_GAP * density, content.height - toolbarHeight)
    val free = content.height - toolbarHeight - gap
    val section = (if (view == ScreenView.FULL) DUAL_FULL_HEIGHT else DUAL_PORTRAIT_HEIGHT) * density
    val largest = minOf(content.width / (PORTRAIT_WIDTH * density), MAX_SCALE)
    val smallest = minOf(largest, 1f, free * (1 - MIN_SCREENS_SHARE) / section)
    val area = Box(content.left, content.top, content.right, content.top + free - section * smallest)
    val screens = dualScreens(area, view, beside)
    val game = union(screens)
    // What the screens cannot use goes to the buttons.
    val scale = ((free - game.height) / section).coerceIn(smallest, largest)
    val toolbar = Box(content.left, game.bottom + gap, content.right, game.bottom + gap + toolbarHeight)
    val padHeight = section * scale
    val zone = centeredBox(content, PORTRAIT_WIDTH * density * scale, padHeight, content.bottom - padHeight)
    val spread = if (isTablet(width, height, density)) zone.left - content.left else 0f
    return ScreenFrame(game, toolbar, mapOf(Zone.PORTRAIT to zone), scale, spread = spread, screens = screens)
}

/** Two screens side by side between the rails. */
internal fun dualRailFrame(
    width: Int, height: Int, safe: Box, density: Float, view: ScreenView, gestures: Box = safe,
): ScreenFrame {
    val content = contentBox(width, height, safe)
    val rail = if (isTablet(width, height, density)) DUAL_RAIL_TABLET * density else
        (content.width * DUAL_RAIL_SHARE).coerceIn(DUAL_RAIL_MIN * density, DUAL_RAIL_MAX * density)
    val between = maxOf(content.width - 2 * rail, content.width / 3)
    val area = centeredBox(content, between, content.height)
    val height0 = union(dualScreens(area, view, beside = true)).height
    val screens = dualScreens(centeredBox(content, between, height0), view, beside = true)
    return railFrame(width, height, safe, density, gestures, union(screens)).copy(screens = screens)
}
