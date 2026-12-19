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
)

internal const val PORTRAIT_WIDTH = 390f
internal const val PORTRAIT_HEIGHT = 404f
internal const val RAIL_WIDTH = 162f
internal const val RAIL_HEIGHT = 390f
private const val MIN_SCALE = .85f
private const val MAX_SCALE = 1.3f
private const val GAME_ASPECT = 4f / 3f
/** Landscape controls span this share of their rail's width, centered in it. */
private const val RAIL_FILL = .9f
/** How far control sizes may outgrow the height before positions are compressed. */
private const val RAIL_SQUEEZE = 1.04f

// safe and gesture boxes carry an inset distance on each edge.
internal fun portraitFrame(width: Int, height: Int, safe: Box, density: Float): ScreenFrame {
    val content = contentBox(width, height, safe)
    val toolbarHeight = minOf(44 * density, content.height)
    val gap = minOf(4 * density, content.height - toolbarHeight)
    val sectionHeight = PORTRAIT_HEIGHT * density
    val widthScale = minOf(content.width / (PORTRAIT_WIDTH * density), MAX_SCALE)
    val fullGameHeight = content.width / GAME_ASPECT
    val floor = minOf(widthScale, MIN_SCALE, content.height / sectionHeight)
    val fittingScale = (content.height - fullGameHeight - gap - toolbarHeight) / sectionHeight
    val scale = fittingScale.coerceIn(floor, widthScale)
    val gameHeight = if (fittingScale >= floor) fullGameHeight else {
        maxOf(content.height - gap - toolbarHeight - sectionHeight * scale, content.height / 4)
            .coerceAtMost(fullGameHeight)
    }
    val game = centeredBox(content, gameHeight * GAME_ASPECT, gameHeight, content.top)
    val toolbarTop = minOf(game.bottom + gap, content.bottom - toolbarHeight)
    val toolbar = Box(content.left, toolbarTop, content.right, toolbarTop + toolbarHeight)
    val padHeight = sectionHeight * scale
    val zone = centeredBox(content, PORTRAIT_WIDTH * density * scale, padHeight, content.bottom - padHeight)
    return ScreenFrame(game, toolbar, mapOf(Zone.PORTRAIT to zone), scale)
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
    val railFloor = RAIL_WIDTH * density * MIN_SCALE / RAIL_FILL
    val gameWidth = if ((content.width - fullGameWidth) / 2 >= railFloor) fullGameWidth else {
        maxOf(content.width - 2 * railFloor, content.width / 3).coerceAtMost(fullGameWidth)
    }
    val gameHeight = gameWidth / GAME_ASPECT
    val game = centeredBox(content, gameWidth, gameHeight)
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
    return ScreenFrame(game, null, mapOf(
        Zone.LEFT_RAIL to centeredBox(leftRail, zoneWidth, zoneHeight),
        Zone.RIGHT_RAIL to centeredBox(rightRail, zoneWidth, zoneHeight),
    ), scale, yScale)
}

/** Where a control is placed, hit padding included. */
internal fun ScreenFrame.placementBox(place: Placement, density: Float, hitPad: Boolean = true): Box {
    val zone = zones.getValue(place.zone)
    val unit = scale * density
    // Sizes follow scale; centers follow yScale, which is smaller when the rail is compressed.
    val centerY = zone.top + (place.y + place.h / 2) * yScale * density
    val halfHeight = (place.h / 2 + if (hitPad) place.hitPadY else 0f) * unit
    return Box(zone.left + place.x * unit, centerY - halfHeight,
        zone.left + (place.x + place.w) * unit, centerY + halfHeight)
}

private fun contentBox(width: Int, height: Int, insets: Box): Box {
    val left = insets.left.coerceIn(0f, width.toFloat())
    val top = insets.top.coerceIn(0f, height.toFloat())
    return Box(left, top, (width - insets.right).coerceIn(left, width.toFloat()),
        (height - insets.bottom).coerceIn(top, height.toFloat()))
}

private fun centeredBox(
    area: Box,
    width: Float,
    height: Float,
    top: Float = area.top + (area.height - height) / 2,
): Box {
    val left = area.left + (area.width - width) / 2
    return Box(left, top, left + width, top + height)
}
