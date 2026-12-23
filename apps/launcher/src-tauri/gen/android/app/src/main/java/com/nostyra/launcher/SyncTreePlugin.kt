package com.nostyra.launcher

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.CancellationSignal
import android.os.OperationCanceledException
import android.provider.DocumentsContract
import android.system.ErrnoException
import android.system.OsConstants
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileNotFoundException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.atomic.AtomicBoolean

@InvokeArg
class SyncTreeArgs {
    lateinit var uri: String
    var path = ""
    var dest = ""
    var source = ""
    var recursive = false
    var keepRead = false
    var limit: Long? = null
    var timeoutMs = 15000L
}

internal fun newlyPersistedFlags(hadRead: Boolean, hadWrite: Boolean): Int =
    (if (hadRead) 0 else Intent.FLAG_GRANT_READ_URI_PERMISSION) or
        (if (hadWrite) 0 else Intent.FLAG_GRANT_WRITE_URI_PERMISSION)

private const val BOTH = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
private const val EXTERNAL = "com.android.externalstorage.documents"

internal fun syncTreeLabel(authority: String, id: String, displayName: String?): String {
    if (authority == EXTERNAL && ':' in id) {
        val volume = id.substringBefore(':').let { if (it == "primary") "Internal storage" else it }
        return "$volume/${id.substringAfter(':')}".trimEnd('/')
    }
    // Only interpret a provider ID as a path when its leaf matches the display name.
    val name = displayName ?: return authority
    val path = id.substringAfter(':').trimStart('/')
    return if (path.endsWith("/$name") && "://" !in id) "$authority/$path" else "$authority/$name"
}

private fun failure(error: Exception): JSObject {
    val code = when {
        error is SecurityException -> "denied"
        error is OperationCanceledException || Thread.currentThread().isInterrupted -> "timeout"
        generateSequence<Throwable>(error) { it.cause }.any {
            it is ErrnoException && it.errno == OsConstants.ENOSPC || it.message?.contains("ENOSPC") == true
        } -> "full"
        error is FileNotFoundException -> "not_found"
        else -> "io"
    }
    return JSObject().put("error", code)
}

@TauriPlugin
class SyncTreePlugin(private val activity: Activity) : Plugin(activity) {
    private companion object { val cleaned = AtomicBoolean() }
    private val io = SyncTreeIo(JSObject().put("error", "timeout"))
    private val scratch get() = File(activity.cacheDir, "sync-tree")
    private val resolver get() = activity.contentResolver

    override fun load(webView: WebView) {
        if (cleaned.compareAndSet(false, true)) scratch.listFiles()?.forEach { it.deleteRecursively() }
    }

    @Command
    fun chooseSyncTree(invoke: Invoke) {
        try {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
                .addFlags(BOTH or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
            startActivityForResult(invoke, intent, "syncResult")
        } catch (e: Exception) { invoke.resolve(failure(e)) }
    }

    @ActivityCallback
    fun syncResult(invoke: Invoke, result: ActivityResult) {
        if (result.resultCode != Activity.RESULT_OK) {
            invoke.resolve(JSObject().put("uri", org.json.JSONObject.NULL))
            return
        }
        try {
            val intent = checkNotNull(result.data)
            val uri = checkNotNull(intent.data)
            if (intent.flags and BOTH != BOTH) throw SecurityException()
            val previous = resolver.persistedUriPermissions.firstOrNull { it.uri == uri }
            val added = newlyPersistedFlags(previous?.isReadPermission == true, previous?.isWritePermission == true)
            resolver.takePersistableUriPermission(uri, BOTH)
            fun finish(reply: JSObject) {
                activity.runOnUiThread {
                    if (added != 0 && reply.has("error")) {
                        runCatching { resolver.releasePersistableUriPermission(uri, added) }
                    }
                    invoke.resolve(reply)
                }
            }
            try {
                enqueue(SyncTreeArgs().also { it.uri = uri.toString() }, "choose", ::finish)
            } catch (e: Exception) { finish(failure(e)) }
        } catch (e: Exception) { invoke.resolve(failure(e)) }
    }

    // Sync is the only feature persisting write access. ROM grants are read-only.
    @Command
    fun persistedSyncTrees(invoke: Invoke) {
        try {
            val uris = JSArray()
            resolver.persistedUriPermissions.filter { it.isWritePermission && DocumentsContract.isTreeUri(it.uri) }
                .forEach { uris.put(it.uri.toString()) }
            invoke.resolve(JSObject().put("uris", uris))
        } catch (e: Exception) { invoke.resolve(failure(e)) }
    }

    @Command
    fun releaseSyncTree(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(SyncTreeArgs::class.java)
            val flags = if (args.keepRead) Intent.FLAG_GRANT_WRITE_URI_PERMISSION else BOTH
            resolver.releasePersistableUriPermission(Uri.parse(args.uri), flags)
            invoke.resolve(JSObject())
        } catch (e: Exception) { invoke.resolve(failure(e)) }
    }

    @Command fun checkSyncTree(invoke: Invoke) = submit(invoke, "check")
    @Command fun syncTreeList(invoke: Invoke) = submit(invoke, "list")
    @Command fun syncTreeExport(invoke: Invoke) = submit(invoke, "export")
    @Command fun syncTreeImport(invoke: Invoke) = submit(invoke, "import")
    @Command fun syncTreeDelete(invoke: Invoke) = submit(invoke, "delete")

    private fun submit(invoke: Invoke, op: String) {
        try { enqueue(invoke.parseArgs(SyncTreeArgs::class.java), op) { invoke.resolve(it) } }
        catch (e: Exception) { invoke.resolve(failure(e)) }
    }

    private fun enqueue(args: SyncTreeArgs, op: String, reply: (JSObject) -> Unit) {
        val signal = CancellationSignal()
        val timeout = args.timeoutMs.coerceIn(1, 60000)
        val deadline = System.nanoTime() + timeout * 1000000
        io.run(timeout, signal::cancel, { trees ->
            try {
                val uri = Uri.parse(args.uri)
                val id = DocumentsContract.getTreeDocumentId(uri)
                val store = ResolverDocumentStore(resolver, uri, signal)
                if (op == "check" || op == "choose") {
                    val persisted = resolver.persistedUriPermissions.any {
                        it.uri == uri && it.isReadPermission && it.isWritePermission
                    }
                    val root = if (persisted) store.stat(id) else null
                    val granted = root?.dir == true
                    if (op == "choose" && !granted) throw SecurityException()
                    val label = syncTreeLabel(checkNotNull(uri.authority), id, root?.name)
                    JSObject().put("uri", args.uri).put("identity", "${uri.authority}/$id")
                        .put("granted", granted).put("label", label)
                } else {
                    val docs = trees.getOrPut(args.uri) { SyncDocuments(id, uri.authority == EXTERNAL) }
                    docs.using(store) {
                        when (op) {
                            "list" -> {
                                val entries = JSArray()
                                list(args.path).forEach { entries.put(JSObject().put("name", it.name).put("dir", it.dir)) }
                                JSObject().put("entries", entries)
                            }
                            "export" -> {
                                val dest = privateFile(args.dest)
                                val size = read(args.path).use { input ->
                                    local { dest.outputStream() }.use { copy(input, it, deadline, args.limit) }
                                }
                                JSObject().put("size", size)
                            }
                            "import" -> {
                                val source = privateFile(args.source)
                                val size = local { source.inputStream() }.use { input ->
                                    write(args.path, input.channel.size()) { copy(input, it, deadline, null) }
                                }
                                JSObject().put("size", size)
                            }
                            "delete" -> { delete(args.path, args.recursive); JSObject() }
                            else -> error("Unknown command")
                        }
                    }
                }
            } catch (e: Exception) { failure(e) }
        }, reply)
    }

    private fun privateFile(path: String): File = File(path).canonicalFile.also {
        require(it.path.startsWith(scratch.canonicalPath + File.separator))
    }

    private fun <T> local(open: () -> T): T = try { open() }
        catch (e: FileNotFoundException) { throw java.io.IOException(e) }

    private fun copy(input: InputStream, output: OutputStream, deadline: Long, limit: Long?): Long {
        val buffer = ByteArray(65536)
        var total = 0L
        while (true) {
            if (System.nanoTime() >= deadline) throw OperationCanceledException()
            val n = input.read(buffer)
            if (n < 0) return total
            if (System.nanoTime() >= deadline) throw OperationCanceledException()
            total += n
            check(limit == null || total <= limit)
            output.write(buffer, 0, n)
        }
    }
}
