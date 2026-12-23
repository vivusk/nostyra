package com.nostyra.launcher

import android.content.ContentResolver
import android.net.Uri
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.system.Os
import android.system.OsConstants
import java.io.FileNotFoundException
import java.io.InputStream
import java.io.OutputStream

internal class ResolverDocumentStore(
    private val resolver: ContentResolver,
    private val tree: Uri,
    private val signal: CancellationSignal,
) : SyncDocumentStore {
    private fun uri(id: String) = DocumentsContract.buildDocumentUriUsingTree(tree, id)

    private fun query(target: Uri): List<SyncDoc> {
        val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE)
        signal.throwIfCanceled()
        val cursor = resolver.query(target, columns, null, null, null, signal)
            ?: throw UnavailableCursor()
        return cursor.use {
            RomTreePlugin.requireCompleteListing(it)
            buildList {
                while (it.moveToNext()) {
                    signal.throwIfCanceled()
                    add(SyncDoc(it.getString(0), it.getString(1), it.getString(2) == Document.MIME_TYPE_DIR,
                        if (it.isNull(3)) null else it.getLong(3)))
                }
                RomTreePlugin.requireCompleteListing(it)
            }
        }
    }

    override fun stat(id: String): SyncDoc? = try {
        query(uri(id)).also { check(it.size <= 1) }.firstOrNull()
    } catch (_: FileNotFoundException) { null }

    override fun children(id: String) = query(DocumentsContract.buildChildDocumentsUriUsingTree(tree, id))

    override fun create(parent: String, name: String, dir: Boolean): String {
        signal.throwIfCanceled()
        val mime = if (dir) Document.MIME_TYPE_DIR else "application/octet-stream"
        return DocumentsContract.getDocumentId(checkNotNull(
            DocumentsContract.createDocument(resolver, uri(parent), mime, name)))
    }

    override fun delete(id: String) {
        signal.throwIfCanceled()
        check(DocumentsContract.deleteDocument(resolver, uri(id)))
    }

    override fun read(id: String): InputStream {
        signal.throwIfCanceled()
        return ParcelFileDescriptor.AutoCloseInputStream(
            checkNotNull(resolver.openFileDescriptor(uri(id), "r", signal)))
    }

    override fun write(id: String, copy: (OutputStream) -> Long) {
        signal.throwIfCanceled()
        val fd = checkNotNull(resolver.openFileDescriptor(uri(id), "wt", signal))
        ParcelFileDescriptor.AutoCloseOutputStream(fd).use { output ->
            val size = copy(output)
            output.flush()
            // Pipes have neither a seek position nor syncable backing storage.
            if (OsConstants.S_ISREG(Os.fstat(output.fd).st_mode)) {
                output.channel.truncate(size)
                output.fd.sync()
            }
        }
    }
}
