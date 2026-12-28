package com.nostyra.launcher

internal data class Box(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width get() = right - left
    val height get() = bottom - top

    companion object {
        val ZERO = Box(0f, 0f, 0f, 0f)
    }
}

internal enum class Zone { PORTRAIT, LEFT_RAIL, RIGHT_RAIL }

internal data class ScreenFrame(
    val game: Box,
    val toolbar: Box?,
    val zones: Map<Zone, Box>,
    val scale: Float,
    /** Scale of vertical positions; below [scale] when the controls are compressed to fit the height. */
    val yScale: Float = scale,
    /** Portrait tablets: controls left of the zone's middle move this far left, those right of
     *  it this far right, so the D-pad and face buttons sit under the thumbs at the edges. */
    val spread: Float = 0f,
    /** Upper and lower screen of a console with two; [game] is then the area of both. */
    val screens: List<Box> = emptyList(),
)

internal const val PORTRAIT_WIDTH = 390f
internal const val PORTRAIT_HEIGHT = 404f
internal const val RAIL_WIDTH = 162f
internal const val RAIL_HEIGHT = 390f
internal const val TOOLBAR_HEIGHT = 44f
internal const val TOOLBAR_GAP = 4f
private const val MIN_SCALE = .85f
internal const val MAX_SCALE = 1.3f
internal const val GAME_ASPECT = 4f / 3f
/** Landscape controls span this share of their rail's width, centered in it. */
private const val RAIL_FILL = .9f
/** How far control sizes may outgrow the height before positions are compressed. */
private const val RAIL_SQUEEZE = 1.04f
/** Shortest side, in dp, from which a screen is a tablet. */
private const val TABLET_DP = 600f
/** Tablets: the game shrinks before the landscape controls drop below this scale. */
private const val TABLET_MIN_SCALE = 1f
/** Landscape tablets: the D-pad and face buttons are centered at this share of the screen height
 *  from the top, two fifths up from the bottom, where the thumbs rest. */
private const val TABLET_THUMB_LINE = .6f
/** Center of the D-pad and face buttons in the SNES rail layout (PlayStation sits 8 lower). */
private const val RAIL_THUMB_CENTER = 269f

internal fun isTablet(width: Int, height: Int, density: Float) = minOf(width, height) / density >= TABLET_DP

// safe and gesture boxes carry an inset distance on each edge.
/** [fitPad]: in a low window the pad shrinks until it fits under the toolbar. */
internal fun portraitFrame(
    width: Int, height: Int, safe: Box, density: Float, fitPad: Boolean = false,
): ScreenFrame {
    val content = contentBox(width, height, safe)
    val toolbarHeight = minOf(TOOLBAR_HEIGHT * density, content.height)
    val gap = minOf(TOOLBAR_GAP * density, content.height - toolbarHeight)
    val sectionHeight = PORTRAIT_HEIGHT * density
    val widthScale = minOf(content.width / (PORTRAIT_WIDTH * density), MAX_SCALE)
    val fullGameHeight = content.width / GAME_ASPECT
    val smallestGame = content.height / 4
    val padSpace = if (fitPad) content.height - smallestGame - gap - toolbarHeight else content.height
    val floor = minOf(widthScale, MIN_SCALE, padSpace / sectionHeight)
    val fittingScale = (content.height - fullGameHeight - gap - toolbarHeight) / sectionHeight
    val scale = fittingScale.coerceIn(floor, widthScale)
    val gameHeight = if (fittingScale >= floor) fullGameHeight else {
        maxOf(content.height - gap - toolbarHeight - sectionHeight * scale, smallestGame)
            .coerceAtMost(fullGameHeight)
    }
    val game = centeredBox(content, gameHeight * GAME_ASPECT, gameHeight, content.top)
    val toolbarTop = minOf(game.bottom + gap, content.bottom - toolbarHeight)
    val toolbar = Box(content.left, toolbarTop, content.right, toolbarTop + toolbarHeight)
    val padHeight = sectionHeight * scale
    val zone = centeredBox(content, PORTRAIT_WIDTH * density * scale, padHeight, content.bottom - padHeight)
    // A tablet is held at its lower sides: the D-pad and face buttons go to the edges.
    val spread = if (isTablet(width, height, density)) zone.left - content.left else 0f
    return ScreenFrame(game, toolbar, mapOf(Zone.PORTRAIT to zone), scale, spread = spread)
}

internal fun landscapeFrame(
    width: Int,
    height: Int,
    safe: Box,
    density: Float,
    gestures: Box = safe,
): ScreenFrame {
    val content = contentBox(width, height, safe)
    val fullGameWidth = content.height * GAME_ASPECT
    val tablet = isTablet(width, height, density)
    val railFloor = RAIL_WIDTH * density * (if (tablet) TABLET_MIN_SCALE else MIN_SCALE) / RAIL_FILL
    val gameWidth = if ((content.width - fullGameWidth) / 2 >= railFloor) fullGameWidth else {
        maxOf(content.width - 2 * railFloor, content.width / 3).coerceAtMost(fullGameWidth)
    }
    val gameHeight = gameWidth / GAME_ASPECT
    return railFrame(width, height, safe, density, gestures, centeredBox(content, gameWidth, gameHeight))
}

/** The controls beside a game that lies in the middle. */
internal fun railFrame(
    width: Int, height: Int, safe: Box, density: Float, gestures: Box, game: Box,
): ScreenFrame {
    val tablet = isTablet(width, height, density)
    // The side and top gesture insets come from the hidden system bars: taps there still reach
    // the controls, so only the bottom gesture area (home swipe) is kept clear.
    val controlArea = contentBox(width, height, Box(
        safe.left, safe.top, safe.right, maxOf(safe.bottom, gestures.bottom),
    ))
    val leftRail = Box(minOf(controlArea.left, game.left), controlArea.top, game.left, controlArea.bottom)
    val rightRail = Box(game.right, controlArea.top, maxOf(game.right, controlArea.right), controlArea.bottom)
    val heightScale = controlArea.height / (RAIL_HEIGHT * density)
    val scale = minOf(
        RAIL_FILL * minOf(leftRail.width, rightRail.width) / (RAIL_WIDTH * density),
        heightScale * RAIL_SQUEEZE, MAX_SCALE,
    )
    val yScale = minOf(scale, heightScale)
    val zoneWidth = RAIL_WIDTH * density * scale
    val zoneHeight = RAIL_HEIGHT * density * yScale
    // Phones center the controls; a tablet is gripped a little below its middle.
    val thumbTop = height * TABLET_THUMB_LINE - RAIL_THUMB_CENTER * density * yScale
    val zoneTop = if (!tablet) null else
        minOf(thumbTop, controlArea.bottom - zoneHeight).coerceAtLeast(controlArea.top)
    return ScreenFrame(game, null, mapOf(
        Zone.LEFT_RAIL to centeredBox(leftRail, zoneWidth, zoneHeight, zoneTop ?: centeredTop(leftRail, zoneHeight)),
        Zone.RIGHT_RAIL to centeredBox(rightRail, zoneWidth, zoneHeight, zoneTop ?: centeredTop(rightRail, zoneHeight)),
    ), scale, yScale)
}

/** Where a control is placed, hit padding included. */
internal fun ScreenFrame.placementBox(place: Placement, density: Float, hitPad: Boolean = true): Box {
    val zone = zones.getValue(place.zone)
    val unit = scale * density
    // Sizes follow scale; centers follow yScale, which is smaller when the rail is compressed.
    val centerY = zone.top + (place.y + place.h / 2) * yScale * density
    val halfHeight = (place.h / 2 + if (hitPad) place.hitPadY else 0f) * unit
    val offset = place.x + place.w / 2 - zone.width / unit / 2
    val shift = when {
        offset < -.5f -> -spread
        offset > .5f -> spread
        else -> 0f
    }
    val left = zone.left + place.x * unit + shift
    return Box(left, centerY - halfHeight, left + place.w * unit, centerY + halfHeight)
}

internal fun contentBox(width: Int, height: Int, insets: Box): Box {
    val left = insets.left.coerceIn(0f, width.toFloat())
    val top = insets.top.coerceIn(0f, height.toFloat())
    return Box(left, top, (width - insets.right).coerceIn(left, width.toFloat()),
        (height - insets.bottom).coerceIn(top, height.toFloat()))
}

/** Where a picture of this shape is drawn in an area, as [gameFrameBounds] does. */
internal fun pictureBox(area: Box, aspect: Float): Box {
    val width = minOf(area.width, area.height * aspect)
    return centeredBox(area, width, width / aspect)
}

private fun centeredTop(area: Box, height: Float) = area.top + (area.height - height) / 2

internal fun centeredBox(
    area: Box,
    width: Float,
    height: Float,
    top: Float = centeredTop(area, height),
): Box {
    val left = area.left + (area.width - width) / 2
    return Box(left, top, left + width, top + height)
}
