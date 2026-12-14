package com.nostyra.launcher

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import app.tauri.plugin.JSObject

internal class RomDocuments(private val resolver: ContentResolver, private val tree: Uri) {
    private val root = DocumentsContract.getTreeDocumentId(tree)

    data class Entry(val id: String, val name: String, val directory: Boolean, val size: Long?, val parent: String)

    fun file(entry: Entry) = JSObject()
        .put("uri", DocumentsContract.buildDocumentUriUsingTree(tree, entry.id).toString())
        .put("name", entry.name)
        .put("size", entry.size)
        .put("parent", entry.parent)

    fun folders(): Sequence<List<Entry>> = sequence {
        val pending = ArrayDeque<String>()
        val seen = mutableSetOf<String>()
        pending.add(root)
        while (pending.isNotEmpty()) {
            val parent = pending.removeFirst()
            if (!seen.add(parent)) continue
            val entries = children(parent)
            entries.filter { it.directory }.forEach { pending.add(it.id) }
            yield(entries)
        }
    }

    fun siblings(document: Uri): List<Entry> {
        val target = DocumentsContract.getDocumentId(document)
        val path = runCatching { DocumentsContract.findDocumentPath(resolver, document)?.path }.getOrNull()
        if (path != null && path.firstOrNull() == root && path.lastOrNull() == target && path.size >= 2) {
            val entries = children(path[path.lastIndex - 1])
            if (entries.any { it.id == target }) return entries
        }
        // Some providers omit findDocumentPath. Document IDs may be opaque.
        return folders().firstOrNull { entries -> entries.any { it.id == target } }
            ?: throw IllegalStateException("ROM was not found in the selected folder")
    }

    private fun children(parent: String): List<Entry> {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent)
        val projection = arrayOf(
            Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE,
        )
        val cursor = resolver.query(uri, projection, null, null, null)
            ?: throw IllegalStateException("Folder provider returned no listing")
        return cursor.use {
            RomTreePlugin.requireCompleteListing(it)
            val sizeColumn = it.getColumnIndex(Document.COLUMN_SIZE)
            buildList {
                while (it.moveToNext()) {
                    val id = it.getString(0) ?: throw IllegalStateException("Missing document ID")
                    val name = it.getString(1) ?: throw IllegalStateException("Missing document name")
                    val mime = it.getString(2) ?: throw IllegalStateException("Missing document type")
                    val size = if (sizeColumn >= 0 && !it.isNull(sizeColumn)) {
                        it.getLong(sizeColumn).takeIf { value -> value >= 0 }
                    } else null
                    add(Entry(id, name, mime == Document.MIME_TYPE_DIR, size, parent))
                }
                RomTreePlugin.requireCompleteListing(it)
            }
        }
    }
}
