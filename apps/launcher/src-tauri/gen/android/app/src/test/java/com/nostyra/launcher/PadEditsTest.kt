package com.nostyra.launcher

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PadEditsTest {
    private val window = Box(10f, 20f, 410f, 820f)

    @Test fun changesAreReadBackAsTheyWereKept() {
        val edits = PadEdits(picture = Shift(.1f, -.25f), pictureScale = 1.35f)
            .move(PadControl.DPAD, Shift(-.05f, .125f)).move(PadControl.MENU, Shift(.5f, 0f))
            .toggle(PadControl.L).toggle(PadControl.SAVE_STATE)
        assertEquals(edits, PadEdits.parse(edits.stored()))
        assertEquals("", PadEdits().stored())
        assertEquals(PadEdits(), PadEdits.parse(null))
    }

    @Test fun whatCannotBeReadIsLeftOut() {
        val text = "NEW=0.1,0.2;hidden=NEW;hidden=MENU;A=0.5;B=0.1,NaN;;picture=0,0,99;X=0.1,0.2,0.3;L=Infinity,0.25"
        val edits = PadEdits.parse(text)
        assertEquals(mapOf(PadControl.B to Shift(.1f, 0f), PadControl.L to Shift(0f, .25f)), edits.moved)
        assertEquals(emptySet<PadControl>(), edits.hidden)
        assertEquals(MAX_PICTURE_SCALE, edits.pictureScale, 0f)
    }

    @Test fun menuIsNeverHiddenAndTheEyeShowsAButtonAgain() {
        assertEquals(PadEdits(), PadEdits().toggle(PadControl.MENU))
        assertEquals(PadEdits(), PadEdits().toggle(PadControl.A).toggle(PadControl.A))
    }

    @Test fun nothingLeavesTheWindow() {
        val box = Box(30f, 40f, 90f, 100f)
        assertEquals(box, box.shifted(Shift.NONE, window))
        assertEquals(Box(350f, 760f, 410f, 820f), box.shifted(Shift(5f, 5f), window))
        assertEquals(Box(10f, 20f, 70f, 80f), box.shifted(Shift(-5f, -5f), window))
        val target = Box(200f, 300f, 260f, 360f)
        val moved = box.shifted(box.shiftTo(target, window), window)
        assertEquals(target.left, moved.left, .01f)
        assertEquals(target.top, moved.top, .01f)
    }

    @Test fun everyButtonOfEveryPadStaysInReachInEveryWindow() {
        val sizes = listOf(393 to 873, 873 to 393, 360 to 640, 640 to 360, 720 to 1152, 1152 to 720, 690 to 829, 829 to 690)
        for (kind in PadKind.entries) for ((width, height) in sizes) {
            val below = controlsBelow(kind, width, height)
            val frame = if (below) portraitFrame(width, height, Box.ZERO, 1f) else landscapeFrame(width, height, Box.ZERO, 1f)
            val all = Box(0f, 0f, width.toFloat(), height.toFloat())
            val boxes = padLayout(kind, below).filter { kind != PadKind.DS }.map { frame.placementBox(it, 1f) } +
                frame.toolbar?.let { toolbarBoxes(kind, it, 1f).values }.orEmpty()
            for (box in boxes) for (shift in listOf(Shift(2f, -2f), Shift(-2f, 2f), Shift(.3f, .3f))) {
                val moved = box.shifted(shift, all)
                assertTrue("$kind $width $moved", moved.left >= 0 && moved.top >= 0 && moved.right <= width + .01f && moved.bottom <= height + .01f)
                assertEquals(box.width, moved.width, .01f)
            }
        }
    }

    @Test fun theToolbarHasItsButtonsAtTheRightEdge() {
        val toolbar = Box(0f, 300f, 390f, 344f)
        val boxes = toolbarBoxes(PadKind.SNES, toolbar, 1f)
        assertEquals(listOf(PadControl.REWIND, PadControl.SAVE_STATE, PadControl.LOAD_STATE, PadControl.MENU), boxes.keys.toList())
        assertEquals(Box(338f, 300f, 382f, 344f), boxes[PadControl.MENU])
        assertEquals(Box(292f, 300f, 336f, 344f), boxes[PadControl.LOAD_STATE])
        assertEquals(6, toolbarBoxes(PadKind.DS, toolbar, 1f).size)
    }

    private fun frame(game: Box, screens: List<Box> = emptyList()) = ScreenFrame(game, null, emptyMap(), 1f, screens = screens)

    @Test fun thePictureGrowsAsFarAsTheWindowAndNoFurther() {
        val display = Box(0f, 0f, 800f, 360f)
        val game = Box(160f, 0f, 640f, 360f)
        assertEquals(game, frame(game).withPicture(PadEdits(), display).game)
        val small = frame(game).withPicture(PadEdits(pictureScale = .5f), display).game
        assertEquals(Box(280f, 90f, 520f, 270f), small)
        // The height is used up, but a wide picture still becomes wider.
        val large = frame(game).withPicture(PadEdits(pictureScale = 1.5f), display).game
        assertEquals(Box(40f, 0f, 760f, 360f), large)
        assertTrue(pictureBox(large, 16f / 9f).width > pictureBox(game, 16f / 9f).width)
        assertEquals(pictureBox(game, 4f / 3f), pictureBox(large, 4f / 3f))
        assertEquals(display, frame(game).withPicture(PadEdits(pictureScale = 3f), display).game)
    }

    @Test fun thePictureMovesByItsMiddle() {
        val display = Box(0f, 0f, 800f, 360f)
        val game = Box(160f, 0f, 640f, 360f)
        val target = Box(0f, 100f, 240f, 280f)
        val shift = game.centerShiftTo(target, display)
        val moved = frame(game).withPicture(PadEdits(picture = shift, pictureScale = .5f), display).game
        assertEquals(target.left, moved.left, .01f)
        assertEquals(target.top, moved.top, .01f)
    }

    @Test fun twoScreensKeepTheirPlacesBesideEachOther() {
        val display = Box(0f, 0f, 800f, 360f)
        val screens = listOf(Box(100f, 50f, 400f, 275f), Box(400f, 50f, 700f, 275f))
        val large = frame(Box(100f, 50f, 700f, 275f), screens).withPicture(PadEdits(pictureScale = 3f), display)
        assertEquals(Box(0f, 12.5f, 800f, 312.5f), large.game)
        assertEquals(Box(0f, 12.5f, 400f, 312.5f), large.screens[0])
        assertEquals(Box(400f, 12.5f, 800f, 312.5f), large.screens[1])
    }

    @Test fun systemsWithTheSamePadShareTheirChanges() {
        fun key(label: String, below: Boolean = true, tablet: Boolean = false) =
            padEditsKey(padProfile(null, label).kind, below, tablet, ScreenView.EQUAL)
        assertEquals(key("NES"), key("GBC"))
        assertNotEquals(key("NES"), key("SNES"))
        assertNotEquals(key("NES"), key("NES", below = false))
        assertNotEquals(key("NES"), key("NES", tablet = true))
        assertNotEquals(
            padEditsKey(PadKind.DS, true, false, ScreenView.EQUAL), padEditsKey(PadKind.DS, true, false, ScreenView.FULL),
        )
        assertFalse(key("NES").contains("EQUAL"))
    }
}
