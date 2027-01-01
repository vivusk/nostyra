package com.nostyra.launcher

import android.app.Activity
import android.content.Intent
import android.database.Cursor
import android.net.Uri
import android.provider.DocumentsContract
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import app.tauri.annotation.InvokeArg
import app.tauri.plugin.JSArray
import java.io.File
import java.util.UUID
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

internal val licenceFile = Regex("""(NOTICE|(LICENSE|THIRD-PARTY)-[A-Za-z0-9_-]+)\.txt""")

@InvokeArg
class LicenceArgs { var name: String = "" }

@InvokeArg
class TreeArgs { lateinit var uri: String }

@InvokeArg
class ListTreeArgs { lateinit var uri: String; lateinit var extensions: Array<String> }

@InvokeArg
class StageFileArgs { lateinit var uri: String; var limit: Long = 32L * 1024 * 1024 }

@InvokeArg
class GameLaunchArgs { lateinit var core: String; lateinit var rom: String; lateinit var system: String; lateinit var save: String; lateinit var journal: String; lateinit var states: String; var patchNotice: String? = null; var systemLabel: String? = null; var rewind: Boolean = false; var resume: Boolean = false; var autoSave: Boolean = true }

@InvokeArg
class EditControlsArgs { lateinit var core: String; lateinit var systemLabel: String; var rewind: Boolean = false }

/** Requests persistent, read-only access to a user-selected document tree. */
@TauriPlugin
class RomTreePlugin(private val activity: Activity) : Plugin(activity) {
    companion object {
        private const val LOCAL_STORAGE = "com.android.externalstorage.documents"

        fun clearStaging(cacheDir: File) {
            File(cacheDir, "rom-staging").listFiles()?.forEach { it.deleteRecursively() }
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
    fun listLicences(invoke: Invoke) {
        try {
            val names = activity.assets.list("").orEmpty().filter(licenceFile::matches)
            invoke.resolve(JSObject().put("names", JSArray.from(names.toTypedArray())))
        } catch (error: Exception) {
            invoke.reject("Cannot list licences", error)
        }
    }

    @Command
    fun readLicence(invoke: Invoke) {
        try {
            val name = invoke.parseArgs(LicenceArgs::class.java).name
            if (!licenceFile.matches(name)) {
                invoke.reject("Unknown licence file")
                return
            }
            val text = activity.assets.open(name).bufferedReader().use { it.readText() }
            invoke.resolve(JSObject().put("text", text))
        } catch (error: Exception) {
            invoke.reject("Unknown licence file", error)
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
            val args = invoke.parseArgs(ListTreeArgs::class.java)
            val tree = Uri.parse(args.uri)
            val documents = RomDocuments(activity.contentResolver, tree)
            val extensions = args.extensions.toSet()
            val result = documents.folders().flatten()
                .filter { !it.directory && it.name.substringAfterLast('.', "").lowercase() in extensions }
                .map(documents::file)
                .toList()
            invoke.resolve(JSObject().put("files", JSArray.from(result.toTypedArray())))
        } catch (error: Exception) {
            invoke.reject("Cannot read folder. Select it again in Settings.")
        }
    }

    @Command
    fun listRomSiblings(invoke: Invoke) {
        try {
            val rom = Uri.parse(invoke.parseArgs(TreeArgs::class.java).uri)
            val documents = RomDocuments(activity.contentResolver, rom)
            val siblings = documents.siblings(rom).filterNot { it.directory }
            val id = DocumentsContract.getDocumentId(rom)
            val name = siblings.first { it.id == id }.name
            val files = siblings.filter { it.id != id }.map(documents::file)
            invoke.resolve(JSObject().put("name", name).put("files", JSArray.from(files.toTypedArray())))
        } catch (_: Exception) {
            invoke.reject("Cannot read files beside the ROM")
        }
    }

    @Command
    fun startGame(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(GameLaunchArgs::class.java)
            require(args.core.matches(Regex("[a-z0-9_-]+")))
            val core = File(activity.applicationInfo.nativeLibraryDir, "libnostyra_${args.core}.so")
            check(core.isFile) { "Core missing: ${args.core}" }
            val intent = Intent(activity, GameActivity::class.java)
            intent.putExtra("core", core.absolutePath)
            intent.putExtra("rom", args.rom); intent.putExtra("system", args.system)
            intent.putExtra("save", args.save); intent.putExtra("journal", args.journal)
            intent.putExtra("states", args.states)
            intent.putExtra("systemLabel", args.systemLabel)
            intent.putExtra("rewind", args.rewind)
            intent.putExtra("resume", args.resume); intent.putExtra("autoSave", args.autoSave)
            intent.putExtra("patchNotice", args.patchNotice)
            activity.startActivity(intent)
            invoke.resolve(JSObject())
        } catch (error: Exception) { invoke.reject("Could not open game") }
    }

    @Command
    fun editControls(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(EditControlsArgs::class.java)
            activity.startActivity(
                Intent(activity, PadEditorActivity::class.java).putExtra("core", args.core)
                    .putExtra("systemLabel", args.systemLabel).putExtra("rewind", args.rewind)
            )
            invoke.resolve(JSObject())
        } catch (error: Exception) { invoke.reject("Could not open the controls") }
    }

    @Command
    fun leaveApp(invoke: Invoke) {
        activity.moveTaskToBack(true)
        invoke.resolve()
    }

    /** A fresh path in the staging folder, which is emptied when the app starts. */
    private fun stagingPath(): File {
        val folder = File(activity.cacheDir, "rom-staging")
        check(folder.isDirectory || folder.mkdirs()) { "Cannot create staging folder" }
        return File(folder, "rom-${UUID.randomUUID()}.tmp")
    }

    /**
     * Hands over the descriptor of a file on this device, to read it in place. Only the system's
     * own storage promises that: a file of a cloud provider may be read over the network.
     */
    @Command
    fun openFile(invoke: Invoke) {
        try {
            val uri = Uri.parse(invoke.parseArgs(TreeArgs::class.java).uri)
            val reply = JSObject().put("path", stagingPath().absolutePath)
            if (uri.authority == LOCAL_STORAGE) {
                activity.contentResolver.openFileDescriptor(uri, "r")?.use { file ->
                    if (OsConstants.S_ISREG(Os.fstat(file.fileDescriptor).st_mode)) {
                        reply.put("fd", file.detachFd())
                    }
                }
            }
            invoke.resolve(reply)
        } catch (_: Exception) {
            invoke.reject("Cannot open the file in the selected folder")
        }
    }

    @Command
    fun stageFile(invoke: Invoke) {
        var temporary: File? = null
        try {
            val args = invoke.parseArgs(StageFileArgs::class.java)
            require(args.limit in 0..(4L * 1024 * 1024 * 1024))
            val file = stagingPath().also { temporary = it }
            val source = activity.contentResolver.openAssetFileDescriptor(Uri.parse(args.uri), "r")
                ?: throw IllegalStateException("Cannot open ROM")
            source.use {
                // -1 if the provider does not know it.
                if (it.length > checkNotNull(file.parentFile).usableSpace) throw NoSpace()
                it.createInputStream().use { input -> file.outputStream().use { target ->
                    val buffer = ByteArray(65536)
                    var total = 0L
                    while (true) {
                        val count = input.read(buffer)
                        if (count < 0) break
                        total += count
                        if (total > args.limit) throw IllegalStateException("ROM is too large")
                        target.write(buffer, 0, count)
                    }
                } }
            }
            invoke.resolve(JSObject().put("path", file.absolutePath))
        } catch (error: Exception) {
            temporary?.delete()
            val full = error is NoSpace || (error.cause as? ErrnoException)?.errno == OsConstants.ENOSPC
            invoke.reject(
                if (full) "Not enough free space on this device for a copy of this game."
                else "Cannot read ROM from selected folder"
            )
        }
    }

    private class NoSpace : Exception()
}
