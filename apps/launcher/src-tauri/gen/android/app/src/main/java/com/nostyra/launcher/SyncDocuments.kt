package com.nostyra.launcher

import java.io.FileNotFoundException
import java.io.InputStream
import java.io.OutputStream

internal data class SyncDoc(val id: String, val name: String, val dir: Boolean, val size: Long? = null)

internal class UnavailableCursor : java.io.IOException()

internal interface SyncDocumentStore {
    fun stat(id: String): SyncDoc?
    fun children(id: String): List<SyncDoc>
    fun create(parent: String, name: String, dir: Boolean): String
    fun delete(id: String)
    fun read(id: String): InputStream
    fun write(id: String, copy: (OutputStream) -> Long)
}

internal class SyncDocuments(private val root: String, private val external: Boolean) {
    fun <R> using(store: SyncDocumentStore, block: Session.() -> R): R = Session(store).block()

    inner class Session(private val store: SyncDocumentStore) {
        // Opaque IDs can survive moves. Never trust a parent from a previous command.
        private val dirs = mutableMapOf<String, String>()

        private fun resolve(path: String, create: Boolean = false, directory: Boolean = false): SyncDoc? {
            if (path.isEmpty()) {
                check(directory)
                return store.stat(root) ?: throw FileNotFoundException()
            }
            val parts = path.split('/')
            require(parts.none { it.isEmpty() || it == "." || it == ".." || '\u0000' in it })
            if (external) {
                val id = if (root.endsWith(':')) root + path else "$root/$path"
                try {
                    store.stat(id)?.let {
                        check(it.id == id && it.name == parts.last() && it.dir == directory)
                        return it
                    }
                    if (!create) return null
                } catch (_: IllegalArgumentException) {
                    // ExternalStorageProvider rejects guessed IDs with missing ancestors.
                    // Only a complete parent listing can establish absence in this case.
                } catch (_: UnavailableCursor) {
                    // A guessed document ID may not be queryable. Confirm by listing its parents.
                }
            }
            var parent = root
            var prefix = ""
            for ((index, name) in parts.withIndex()) {
                prefix = if (index == 0) name else "$prefix/$name"
                val dir = index != parts.lastIndex || directory
                val cached = if (dir) dirs[prefix]?.let { store.stat(it) } else null
                if (dir && prefix in dirs && cached?.name != name) dirs.clear()
                val doc = cached?.takeIf { it.name == name } ?: run {
                    val matches = store.children(parent).filter { it.name == name }
                    check(matches.size <= 1)
                    matches.firstOrNull() ?: run {
                        dirs.clear()
                        if (!create) return null
                        val id = store.create(parent, name, dir)
                        val created = store.stat(id)
                        if (created == null || created.name != name || created.dir != dir) {
                            store.delete(id)
                            error("Provider renamed created document")
                        }
                        created
                    }
                }
                check(doc.dir == dir)
                if (dir) dirs[prefix] = doc.id
                if (index == parts.lastIndex) return doc
                parent = doc.id
            }
            error("Invalid path")
        }

        fun list(path: String): List<SyncDoc> {
            val parent = resolve(path, directory = true) ?: throw FileNotFoundException()
            return store.children(parent.id)
        }

        fun read(path: String): InputStream = store.read(resolve(path)?.id ?: throw FileNotFoundException())

        fun write(path: String, size: Long, copy: (OutputStream) -> Long): Long {
            val doc = checkNotNull(resolve(path, create = true))
            store.write(doc.id) { stream -> copy(stream).also { check(it == size) } }
            check(store.stat(doc.id)?.size == size)
            return size
        }

        fun delete(path: String, recursive: Boolean) {
            require(path.isNotEmpty())
            try {
                val doc = resolve(path, directory = recursive) ?: return
                store.delete(doc.id)
            } catch (_: FileNotFoundException) {
                // Already removed.
            } finally {
                dirs.clear()
            }
        }
    }
}
