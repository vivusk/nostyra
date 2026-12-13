package org.nostyra.launcher

import android.app.Activity
import android.content.Intent
import android.database.Cursor
import android.net.Uri
import android.provider.DocumentsContract
import app.tauri.annotation.InvokeArg
import app.tauri.plugin.JSArray
import java.io.File
import androidx.activity.result.ActivityResult
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class RaCacheArgs { lateinit var data: String }

@InvokeArg
class RaCredentialArgs { lateinit var user: String; lateinit var token: String }

@InvokeArg
class TreeArgs { lateinit var uri: String }

@InvokeArg
class GameLaunchArgs { lateinit var core: String; lateinit var rom: String; lateinit var system: String; lateinit var save: String; lateinit var journal: String }

/** Requests persistent, read-only access to a user-selected document tree. */
@TauriPlugin
class RomTreePlugin(private val activity: Activity) : Plugin(activity) {
    companion object {
        fun clearStaging(cacheDir: File) {
            File(cacheDir, "rom-staging").listFiles()?.forEach { it.delete() }
        }

        internal fun requireCompleteListing(cursor: Cursor) {
            val extras = cursor.extras
            check(
                !extras.containsKey(DocumentsContract.EXTRA_ERROR) &&
                    !extras.getBoolean(DocumentsContract.EXTRA_LOADING, false)
            ) { "Folder provider returned an incomplete listing" }
        }
    }
    @Command
    fun saveRaCredentials(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(RaCredentialArgs::class.java)
            RaCredentials.save(activity, args.user, args.token)
            invoke.resolve()
        } catch (_: Exception) { invoke.reject("Cannot securely store RetroAchievements credentials") }
    }

    @Command
    fun loadRaCredentials(invoke: Invoke) {
        try {
            val credentials = RaCredentials.load(activity)
            invoke.resolve(JSObject().put("user", credentials?.first).put("token", credentials?.second))
        } catch (_: Exception) { invoke.reject("Cannot read RetroAchievements credentials") }
    }

    @Command
    fun clearRaCredentials(invoke: Invoke) {
        try { RaCredentials.clear(activity); invoke.resolve() }
        catch (_: Exception) { invoke.reject("Cannot remove RetroAchievements credentials") }
    }

    @Command
    fun encryptRaCache(invoke: Invoke) {
        try { invoke.resolve(JSObject().put("data", RaCredentials.encrypt(invoke.parseArgs(RaCacheArgs::class.java).data))) }
        catch (_: Exception) { invoke.reject("Cannot encrypt achievement cache") }
    }

    @Command
    fun decryptRaCache(invoke: Invoke) {
        try { invoke.resolve(JSObject().put("data", RaCredentials.decrypt(invoke.parseArgs(RaCacheArgs::class.java).data))) }
        catch (_: Exception) { invoke.reject("Cannot decrypt achievement cache") }
    }

    @Command
    fun chooseTree(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION)
        }
        startActivityForResult(invoke, intent, "treeResult")
    }

    @ActivityCallback
    fun treeResult(invoke: Invoke, result: ActivityResult) {
        if (result.resultCode != Activity.RESULT_OK) {
            invoke.resolve(JSObject().put("uri", null))
            return
        }
        val intent = result.data
        val uri = intent?.data
        if (uri == null) {
            invoke.reject("The selected folder is unavailable")
            return
        }
        try {
            val flags = intent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION
            if (flags == 0) {
                invoke.reject("The selected folder did not grant read access")
                return
            }
            activity.contentResolver.takePersistableUriPermission(uri, flags)
            invoke.resolve(JSObject().put("uri", uri.toString()))
        } catch (error: SecurityException) {
            invoke.reject("The selected folder cannot grant persistent access")
        }
    }
    @Command
    fun listTree(invoke: Invoke) {
        try {
            val tree = Uri.parse(invoke.parseArgs(TreeArgs::class.java).uri)
            val result = mutableListOf<JSObject>()
            val pending = ArrayDeque<String>()
            val seen = mutableSetOf<String>()
            pending.add(DocumentsContract.getTreeDocumentId(tree))
            while (pending.isNotEmpty()) {
                val parent = pending.removeFirst()
                if (!seen.add(parent)) continue
                val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parent)
                val projection = arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE,
                    DocumentsContract.Document.COLUMN_SIZE)
                val cursor = activity.contentResolver.query(children, projection, null, null, null)
                    ?: throw IllegalStateException("Folder provider returned no listing")
                cursor.use {
                    requireCompleteListing(it)
                    while (it.moveToNext()) {
                        val id = it.getString(0) ?: throw IllegalStateException("Missing document ID")
                        val name = it.getString(1) ?: throw IllegalStateException("Missing document name")
                        val mime = it.getString(2) ?: throw IllegalStateException("Missing document type")
                        if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                            pending.add(id)
                        } else if (name.substringAfterLast('.', "").lowercase() in setOf("nes", "sfc", "smc", "gba")) {
                            result.add(JSObject().put("uri", DocumentsContract.buildDocumentUriUsingTree(tree, id).toString())
                                .put("name", name))
                        }
                    }
                    requireCompleteListing(it)
                }
            }
            invoke.resolve(JSObject().put("files", JSArray.from(result.toTypedArray())))
        } catch (error: Exception) {
            invoke.reject("Cannot read folder. Select it again in Settings.")
        }
    }

    @Command
    fun startGame(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(GameLaunchArgs::class.java)
            if (args.core !in setOf("mesen", "snes9x", "mgba")) throw IllegalArgumentException("Unsupported core")
            val intent = Intent(activity, GameActivity::class.java)
            intent.putExtra("core", File(activity.applicationInfo.nativeLibraryDir, "libnostyra_${args.core}.so").absolutePath)
            intent.putExtra("rom", args.rom); intent.putExtra("system", args.system)
            intent.putExtra("save", args.save); intent.putExtra("journal", args.journal)
            activity.startActivity(intent)
            invoke.resolve(JSObject())
        } catch (error: Exception) { invoke.reject("Could not open game") }
    }

    @Command
    fun stageFile(invoke: Invoke) {
        var temporary: File? = null
        try {
            val uri = Uri.parse(invoke.parseArgs(TreeArgs::class.java).uri)
            val stagingDir = File(activity.cacheDir, "rom-staging")
            if (!stagingDir.isDirectory && !stagingDir.mkdirs()) throw IllegalStateException("Cannot create staging folder")
            temporary = File.createTempFile("rom-", ".tmp", stagingDir)
            val input = activity.contentResolver.openInputStream(uri) ?: throw IllegalStateException("Cannot open ROM")
            input.use { source -> temporary.outputStream().use { target ->
                val buffer = ByteArray(65536)
                var total = 0L
                while (true) {
                    val count = source.read(buffer)
                    if (count < 0) break
                    total += count
                    if (total > 32L * 1024 * 1024) throw IllegalStateException("ROM is too large")
                    target.write(buffer, 0, count)
                }
            } }
            invoke.resolve(JSObject().put("path", temporary.absolutePath))
        } catch (error: Exception) {
            temporary?.delete()
            invoke.reject("Cannot read ROM from selected folder")
        }
    }

}
