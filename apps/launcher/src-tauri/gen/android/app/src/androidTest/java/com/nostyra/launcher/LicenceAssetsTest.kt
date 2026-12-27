package com.nostyra.launcher

import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LicenceAssetsTest {
    @Test fun packagedLicences() {
        val assets = InstrumentationRegistry.getInstrumentation().targetContext.assets
        val names = assets.list("").orEmpty().filter(licenceFile::matches)
        assertTrue("NOTICE.txt" in names)
        assertTrue("LICENSE-Nostyra.txt" in names)
        assertTrue("LICENSE-NotoSans.txt" in names)
        assertTrue("LICENSE-NotoSansJP.txt" in names)
        assertTrue("LICENSE-FFmpeg.txt" in names)
        assertTrue("LICENSE-snes9x.txt" in names)
        assertTrue("LICENSE-genesis_plus_gx.txt" in names)
        assertFalse("LICENSE-supafaust.txt" in names)
        val notice = assets.open("NOTICE.txt").bufferedReader().use { it.readText() }
        assertTrue(notice.contains("Nostyra cores"))
        val licence = assets.open("LICENSE-Nostyra.txt").bufferedReader().use { it.readText() }
        assertTrue(licence.contains("Additional permissions"))
        assertTrue(licenceFile.matches("THIRD-PARTY-RUST.txt"))
        assertFalse(licenceFile.matches("THIRD-PARTY-../NOTICE.txt"))
        assertFalse(licenceFile.matches("LICENSE-../NOTICE.txt"))
        assertFalse(licenceFile.matches("../NOTICE.txt"))
    }
}
