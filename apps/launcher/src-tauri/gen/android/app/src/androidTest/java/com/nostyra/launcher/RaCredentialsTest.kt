package com.nostyra.launcher

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class RaCredentialsTest {
    @Test fun cacheEncryptionUsesKeystoreAndRejectsTampering() {
        val text = """{"Token":"test-token","Success":true}"""
        val first = RaCredentials.encrypt(text)
        val second = RaCredentials.encrypt(text)
        assertNotEquals(text, first)
        assertNotEquals(first, second)
        assertFalse(first.contains("test-token"))
        assertEquals(text, RaCredentials.decrypt(first))
        assertEquals(text, RaCredentials.decrypt(second))
        val replacement = if (first[first.length - 4] == 'A') 'B' else 'A'
        val modified = first.substring(0, first.length - 4) + replacement + first.substring(first.length - 3)
        try {
            RaCredentials.decrypt(modified)
            fail("Tampered ciphertext was accepted")
        } catch (_: Exception) {
            // Authentication must reject modified bytes.
        }
    }
}
