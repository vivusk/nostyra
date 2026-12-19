package com.nostyra.launcher

import java.io.ByteArrayOutputStream
import java.io.FileNotFoundException
import java.io.OutputStream
import org.junit.Assert.*
import org.junit.Test

class SyncDocumentsTest {
    private class Store : SyncDocumentStore {
        val docs = mutableMapOf("root" to SyncDoc("root", "root", true))
        val parents = mutableMapOf<String, String>()
        var queries = 0
        var rename = false
        var incomplete = false
        var stale = false
        var rejectGuesses = false
        var unavailable: String? = null
        override fun stat(id: String): SyncDoc? {
            if (rejectGuesses && id !in docs) throw IllegalArgumentException()
            if (id == unavailable && id !in docs) throw UnavailableCursor()
            return docs[id]
        }
        override fun children(id: String): List<SyncDoc> {
            check(!incomplete)
            queries++
            return docs.values.filter { (parents[it.id] ?: it.id.substringBeforeLast('/', "")) == id }
        }
        override fun create(parent: String, name: String, dir: Boolean): String {
            val id = "$parent/$name"
            check(id !in docs)
            docs[id] = SyncDoc(id, if (rename) "$name (1)" else name, dir)
            return id
        }
        override fun delete(id: String) { check(docs.remove(id) != null) }
        override fun read(id: String) = byteArrayOf(42).inputStream()
        override fun write(id: String, copy: (OutputStream) -> Long) {
            val size = copy(ByteArrayOutputStream())
            val doc = docs.getValue(id)
            docs[id] = doc.copy(size = if (stale) maxOf(doc.size ?: 0, size) else size)
        }
    }

    private val store = Store()
    private val tree = SyncDocuments("root", false)
    private fun write(size: Int) = tree.using(store) {
        write("a/b/data", size.toLong()) { it.write(ByteArray(size)); size.toLong() }
    }

    @Test fun fastPathHitAndMiss() {
        store.create("root", "file", false)
        SyncDocuments("root", true).using(store) {
            assertEquals(42, read("file").use { it.read() })
            assertThrows(FileNotFoundException::class.java) { read("unknown") }
            delete("missing", false)
        }
        assertEquals(0, store.queries)
    }

    @Test fun unavailableDirectCursorFallsBackToCompleteWalk() {
        val external = SyncDocuments("root", true)
        store.unavailable = "root/a/file"
        store.incomplete = true
        assertThrows(IllegalStateException::class.java) { external.using(store) { read("a/file") } }
        store.incomplete = false
        external.using(store) {
            write("a/file", 0) { 0L }
            assertEquals(42, read("a/file").use { it.read() })
        }
    }

    @Test fun rejectedGuessedIdChecksParentsBeforeCreation() {
        store.rejectGuesses = true
        SyncDocuments("root", true).using(store) {
            assertThrows(FileNotFoundException::class.java) { read("a/file") }
            write("a/file", 0) { 0L }
            assertEquals(42, read("a/file").use { it.read() })
        }
        assertEquals(3, store.queries)
    }

    @Test fun parentsReusedAndCacheInvalidated() {
        write(20)
        write(10)
        assertEquals(4, store.docs.size)
        tree.using(store) {
            list("a/b")
            store.queries = 0
            list("a/b")
            assertEquals(1, store.queries)
        }
        store.incomplete = true
        assertThrows(IllegalStateException::class.java) { tree.using(store) { list("a/b") } }
        store.incomplete = false
        tree.using(store) { list("a/b") }
        assertEquals(4, store.queries)
        tree.using(store) { delete("missing", false) }
    }

    @Test fun movedDirectoryDoesNotRedirectWriteOrDelete() {
        write(20)
        store.parents["root/a/b"] = "root"
        store.docs["replacement"] = SyncDoc("replacement", "b", true)
        store.parents["replacement"] = "root/a"
        write(5)
        assertEquals(5L, store.docs.getValue("replacement/data").size)
        tree.using(store) { delete("a/b", true) }
        assertFalse("replacement" in store.docs)
        assertTrue("root/a/b" in store.docs)
        assertEquals(20L, store.docs.getValue("root/a/b/data").size)
    }

    @Test fun rollbackOnlyNewGrantBits() {
        assertEquals(3, newlyPersistedFlags(false, false))
        assertEquals(2, newlyPersistedFlags(true, false))
        assertEquals(1, newlyPersistedFlags(false, true))
        assertEquals(0, newlyPersistedFlags(true, true))
    }

    @Test fun readableFolderLabels() {
        val external = "com.android.externalstorage.documents"
        assertEquals("Internal storage/Sync/Saves", syncTreeLabel(external, "primary:Sync/Saves", "Saves"))
        assertEquals("1234-ABCD/A/Saves", syncTreeLabel(external, "1234-ABCD:A/Saves", "Saves"))
        assertEquals("1234-ABCD/B/Saves", syncTreeLabel(external, "1234-ABCD:B/Saves", "Saves"))
        assertEquals("provider/Saves", syncTreeLabel("provider", "opaque-id", "Saves"))
        assertEquals("provider/A/Saves", syncTreeLabel("provider", "A/Saves", "Saves"))
    }

    @Test fun renameRejected() {
        store.rename = true
        assertThrows(IllegalStateException::class.java) { write(20) }
        assertEquals(1, store.docs.size)
    }

    @Test fun ignoredTruncateRejected() {
        write(20)
        store.stale = true
        assertThrows(IllegalStateException::class.java) { write(10) }
    }
}
