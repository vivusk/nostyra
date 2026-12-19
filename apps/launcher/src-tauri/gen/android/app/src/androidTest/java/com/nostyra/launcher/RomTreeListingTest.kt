package com.nostyra.launcher

import android.database.MatrixCursor
import android.os.Bundle
import android.provider.DocumentsContract
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class RomTreeListingTest {
    @Test fun providerErrorAndLoadingCannotBeTreatedAsAnEmptyFolder() {
        MatrixCursor(arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID)).use { cursor ->
            RomTreePlugin.requireCompleteListing(cursor)

            cursor.setExtras(Bundle().apply {
                putString(DocumentsContract.EXTRA_ERROR, "Network unavailable")
            })
            assertThrows(IllegalStateException::class.java) {
                RomTreePlugin.requireCompleteListing(cursor)
            }

            cursor.setExtras(Bundle().apply {
                putBoolean(DocumentsContract.EXTRA_LOADING, true)
            })
            assertThrows(IllegalStateException::class.java) {
                RomTreePlugin.requireCompleteListing(cursor)
            }
        }
    }
}
