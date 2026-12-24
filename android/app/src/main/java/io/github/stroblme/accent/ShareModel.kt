package io.github.stroblme.accent

import android.app.Application
import android.content.Context
import android.net.Uri
import android.widget.Toast
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.stroblme.accent.ffi.Added
import io.github.stroblme.accent.ffi.Place
import io.github.stroblme.accent.ffi.Shared
import io.github.stroblme.accent.ffi.SharedFile
import io.github.stroblme.accent.ffi.To
import io.github.stroblme.accent.ffi.shareAdd
import io.github.stroblme.accent.ffi.shareFolder
import io.github.stroblme.accent.ffi.shareLink
import io.github.stroblme.accent.ffi.sharePlaces
import io.github.stroblme.accent.ui.hasAllFiles
import java.io.File
import java.io.InputStream
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * One share on its way into a vault, which is written on the disk and not opened: the vault hears
 * of it where it is open ([AccentApp.shared]), and finds it on its next walk elsewhere. The files
 * are copied while the sheet stands, since the right to read them ends with it.
 */
internal class ShareModel(app: Application) : AndroidViewModel(app) {
    private val prefs = app.getSharedPreferences("share", Context.MODE_PRIVATE)
    private val dir = File((app as AccentApp).shares, UUID.randomUUID().toString())
    private var copying: Job? = null

    /** The stream being copied, which [onCleared] closes to end a read that never answers. */
    @Volatile
    private var reading: InputStream? = null

    lateinit var share: Share
        private set

    private var type = ""

    /** The address the share is, where it is one alone. */
    var link: String? = null
        private set

    /** The vaults, the one opened last first; a share does not reorder them. */
    val vaults = Recents(app).list(Recents.Kind.Vaults).filter(::isVault)

    var root by mutableStateOf(vaults.firstOrNull())
        private set

    /** The dated notes of [root], once read. */
    var places by mutableStateOf<List<Place>?>(null)
        private set

    var to by mutableStateOf<To?>(null)

    /** The attachment folder kept for [root], as the desktop's setting spells it. */
    var folder by mutableStateOf("")
        private set

    /** The files copied so far, `null` until the last one is. */
    var files by mutableStateOf<List<SharedFile>?>(null)
        private set

    /** Whether the files are all pictures: by the type the intent names until they are copied. */
    val pictures: Boolean
        get() = when (val copied = files) {
            null -> type.startsWith("image/")
            else -> copied.isNotEmpty() && copied.all { it.mime.startsWith("image/") }
        }

    /** Why nothing can be added to [root], which only Accent can put right. */
    var blocked by mutableStateOf<String?>(null)
        private set

    /** What went wrong, for the reader to decide about. */
    var problem by mutableStateOf<String?>(null)
        private set

    /** Add was pressed: the share waits for its files, and is then written. */
    var adding by mutableStateOf(false)
        private set

    /** The share is being written, which nothing stops; until then every way out still holds. */
    var writing by mutableStateOf(false)
        private set

    /** Take [share], of files of the [type] its intent names, once: a turned screen asks again. */
    fun start(share: Share, type: String?) {
        if (copying != null) return
        this.share = share
        this.type = type.orEmpty()
        link = shareLink(share.text)
        if (share.refused > 0) problem = "Accent takes no file by its path: ${files(share.refused)} left out"
        choose(root)
        copying = viewModelScope.launch {
            val copied = mutableListOf<SharedFile>()
            share.files.forEachIndexed { i, address ->
                try {
                    copied += withContext(Dispatchers.IO) {
                        copyShared(getApplication(), Uri.parse(address), type, dir) { reading = it }
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    // Its provider's own failures arrive as they are, of any kind.
                    val which = if (share.files.size == 1) "the file" else "file ${i + 1} of ${share.files.size}"
                    problem = failure("Cannot read $which", e)
                }
            }
            files = copied
        }
    }

    /** Add to the vault at [root], or say what keeps it from being added to. */
    fun choose(root: String?) {
        this.root = root
        places = null
        to = null
        blocked = when {
            !hasAllFiles() -> "Accent may not read or write your notes yet."
            root == null -> "Accent has no notes folder yet."
            else -> null
        }
        if (root == null || blocked != null) return
        folder = prefs.getString("folder:$root", "").orEmpty()
        viewModelScope.launch {
            val found = withContext(Dispatchers.IO) { runCatching { sharePlaces(root) } }
            if (this@ShareModel.root != root) return@launch
            found.onFailure { blocked = failure("Cannot add to ${File(root).name}", it) + "." }
            places = found.getOrNull()
            to = places?.firstOrNull()?.let { To.Day(it.template) } ?: alone
        }
    }

    /** The place that is no dated note: a clip, a note or the files, after what is shared. */
    val alone: To
        get() = when {
            share.files.isNotEmpty() -> To.Files
            link != null -> To.Clip
            else -> To.Note
        }

    /** The note the files stand beside: the one they are added to, or the day's. */
    private fun beside(): String {
        val day = (to as? To.Day)?.template
        return (places?.find { it.template == day } ?: places?.firstOrNull())?.note.orEmpty()
    }

    /** Where in the vault the files go. */
    fun goesTo(): String = shareFolder(folder, beside())

    /** Keep [setting] as [root]'s attachment folder. */
    fun keepFolder(setting: String) {
        folder = setting.trim()
        prefs.edit().putString("folder:$root", folder).apply()
    }

    /** Whether there is something to add, or may still be once the files are copied. */
    fun ready(): Boolean = blocked == null && to != null && when (to) {
        To.Files -> files?.isNotEmpty() ?: true
        else -> share.text.isNotBlank() || (files?.isNotEmpty() ?: share.files.isNotEmpty())
    }

    /**
     * Add the share once its files are copied, and say where it went before [done]. A file that
     * could not be read meanwhile is said first, so the reader decides about the rest.
     */
    fun add(done: () -> Unit) {
        val (root, to) = (root ?: return) to (to ?: return)
        if (adding) return
        adding = true
        viewModelScope.launch {
            val known = problem
            copying?.join()
            val files = files.orEmpty()
            if (problem == known) {
                problem = null
                writing = true
                // Written whole and said, even if the screen is taken away meanwhile.
                withContext(NonCancellable) {
                    withContext(Dispatchers.IO) {
                        runCatching { shareAdd(root, to, Shared(share.text, share.title, files, goesTo())) }
                    }.onSuccess {
                        getApplication<AccentApp>().shared.tryEmit(root to it.wrote)
                        Toast.makeText(getApplication(), said(it, to, files.size), Toast.LENGTH_LONG).show()
                        done()
                    }.onFailure { problem = failure("Cannot add this", it) }
                }
                writing = false
            }
            adding = false
        }
    }

    override fun onCleared() {
        // The copy is cancelled by now, and a read under way ends with its stream.
        runCatching { reading?.close() }
        dir.deleteRecursively()
    }
}

/** "1 file" or "3 files". */
internal fun files(n: Int): String = if (n == 1) "1 file" else "$n files"

/** Where the share went, [files] of them to [Added.rel]'s folder where no note took them. */
internal fun said(added: Added, to: To, files: Int): String {
    val more = if (to == To.Files && files > 1) " and ${files(files - 1)} more" else ""
    return when {
        to is To.Day -> if (added.already) "Already in ${added.rel}" else "Added to ${added.rel}"
        added.already -> "Already there as ${added.rel}$more"
        else -> "Added as ${added.rel}$more"
    }
}
