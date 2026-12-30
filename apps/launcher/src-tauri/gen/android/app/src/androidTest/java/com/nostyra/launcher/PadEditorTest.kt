package com.nostyra.launcher

import android.content.Context
import android.view.View
import android.view.ViewGroup
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class PadEditorTest {
    private val context = dpContext(InstrumentationRegistry.getInstrumentation().targetContext)
    private val preferences = context.getSharedPreferences("pad-editor-test", Context.MODE_PRIVATE)
    private val store = PadEditsStore(preferences)

    private fun screen(label: String) = GameScreenLayout(
        context, View(context), padProfile(null, label), { _, _ -> }, {}, {}, {}, {}, editsStore = store,
    )

    private fun View.arrange(width: Int, height: Int) {
        measure(
            View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY),
        )
        layout(0, 0, width, height)
    }

    private fun find(root: View, name: String): View? {
        if (root.contentDescription == name || (root as? android.widget.TextView)?.text == name) return root
        if (root is ViewGroup) for (index in 0 until root.childCount) find(root.getChildAt(index), name)?.let { return it }
        return null
    }

    @Test fun aButtonIsMovedHiddenAndPutBackForAllSystemsWithThePad() = onMain {
        preferences.edit().clear().commit()
        val screen = screen("NES")
        screen.layoutAt(390, 844)
        screen.editing = true
        val editor = PadEditor(context, screen, { 4f / 3f }, {})
        fun arrange() {
            screen.layoutAt(390, 844)
            editor.arrange(390, 844)
        }
        arrange()
        val before = screen.boxes.getValue(PadControl.A)
        val fingers = Fingers(editor)
        val x = (before.left + before.right) / 2
        val y = (before.top + before.bottom) / 2
        fingers.press(0, x, y)
        fingers.move(0, x - 60, y - 40)
        fingers.lift(0)
        arrange()
        val after = screen.boxes.getValue(PadControl.A)
        // It may have gone to a line close by.
        assertEquals(before.left - 60, after.left, 7f)
        assertEquals(before.top - 40, after.top, 7f)
        assertTrue(screen.solidsBeside(PadControl.A).none { it.clashes(screen.solid(PadControl.A)!!, 1f) })

        checkNotNull(find(editor, "Hide A")).performClick()
        screen.editing = false
        assertEquals(View.GONE, screen.control("A").visibility)
        screen.editing = true
        assertEquals(View.VISIBLE, screen.control("A").visibility)

        // The Game Boy has the same pad, the SNES another one.
        val gameBoy = screen("GB").apply { layoutAt(390, 844) }
        // Kept with five decimals.
        val changed = store[screen.editsKey]
        assertEquals(changed, gameBoy.edits)
        assertEquals(PadEdits(), screen("SNES").apply { layoutAt(390, 844) }.edits)
        // Turned, it has changes of its own.
        gameBoy.layoutAt(844, 390)
        assertEquals(PadEdits(), gameBoy.edits)

        checkNotNull(find(editor, "Reset")).performClick()
        assertEquals(PadEdits(), store[screen.editsKey])
        checkNotNull(find(editor, "Undo")).performClick()
        assertEquals(changed, store[screen.editsKey])
        preferences.edit().clear().commit()
    }

    @Test fun thePictureHasASizeAndMenuHasNoEye() = onMain {
        preferences.edit().clear().commit()
        val screen = screen("GBA")
        screen.layoutAt(844, 390)
        screen.editing = true
        val editor = PadEditor(context, screen, { 3f / 2f }, {})
        editor.arrange(844, 390)
        val fingers = Fingers(editor)
        val picture = screen.pictureArea
        fingers.press(0, picture.left + 20, (picture.top + picture.bottom) / 2)
        fingers.lift(0)
        checkNotNull(find(editor, "Smaller picture")).performClick()
        screen.layoutAt(844, 390)
        assertEquals(picture.width * .95f, screen.pictureArea.width, 1f)
        assertTrue(checkNotNull(find(editor, "Larger picture")).isEnabled)

        val menu = screen.boxes.getValue(PadControl.MENU)
        fingers.press(0, menu.left + 5, menu.top + 5)
        fingers.lift(0)
        assertEquals(null, find(editor, "Hide Menu"))
        assertFalse(PadControl.MENU in screen.edits.hidden)
        preferences.edit().clear().commit()
    }
}
