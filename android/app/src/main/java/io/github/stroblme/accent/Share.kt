package io.github.stroblme.accent

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.util.Log
import androidx.core.content.IntentCompat
import io.github.stroblme.accent.ffi.SharedFile
import io.github.stroblme.accent.ui.displayName
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.util.UUID

/** What another app shares, its files by their providers' addresses. */
internal data class Share(val text: String, val title: String, val files: List<String>, val refused: Int)

/**
 * The share of an intent's extras. A `file:` address is refused: Accent reads every file, so it
 * would open one the sender may not, its own data among them.
 */
internal fun shareOf(text: String?, subject: String?, streams: List<String>): Share {
    val (files, refused) = streams.partition { it.startsWith("content://") }
    return Share(text.orEmpty(), subject.orEmpty(), files, refused.size)
}

/**
 * The share this intent carries. Files are its `EXTRA_STREAM` alone: `ClipData` repeats them, or
 * holds what is not shared, as the picture of the page Chrome sends beside a page's address. An
 * intent whose extras cannot be read carries nothing.
 */
internal fun Intent.share(): Share = runCatching {
    val streams = when (action) {
        Intent.ACTION_SEND_MULTIPLE ->
            IntentCompat.getParcelableArrayListExtra(this, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
        else -> listOfNotNull(IntentCompat.getParcelableExtra(this, Intent.EXTRA_STREAM, Uri::class.java))
    }
    shareOf(
        getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString(),
        getStringExtra(Intent.EXTRA_SUBJECT),
        streams.map(Uri::toString),
    )
}.getOrElse {
    Log.w(Native.TAG, "a share could not be read", it)
    shareOf(null, null, emptyList())
}

/** The most bytes one shared file may hold. */
private const val MOST = 500L * 1000 * 1000

/**
 * [uri]'s file copied into [dir], under the name and type its provider gives it, or else the
 * intent's [type]. [reading] is told the stream while it is read, as closing it is what ends a
 * read its provider never answers.
 */
internal suspend fun copyShared(
    context: Context,
    uri: Uri,
    type: String?,
    dir: File,
    reading: (InputStream?) -> Unit,
): SharedFile {
    val resolver = context.contentResolver
    val mime = runCatching { resolver.getType(uri) }.getOrNull() ?: type.orEmpty()
    val name = displayName(context, uri).orEmpty()
    dir.mkdirs()
    val copy = File(dir, UUID.randomUUID().toString())
    val stream = resolver.openInputStream(uri) ?: throw IOException("its app does not hand it over")
    try {
        reading(stream)
        // The vault takes a copy of the copy, so half the free space is all there is.
        copy.outputStream().use { stream.copyCancellably(it, minOf(MOST, dir.usableSpace / 2)) }
    } catch (e: Throwable) {
        copy.delete()
        throw e
    } finally {
        reading(null)
        stream.close()
    }
    return asJpeg(SharedFile(copy.path, name, mime))
}

/** A HEIC picture, which neither app draws, as a JPEG, or [file] as it was sent if it cannot be read. */
private fun asJpeg(file: SharedFile): SharedFile {
    val name = jpegName(file.name, file.mime) ?: return file
    val jpeg = File("${file.path}.jpg")
    try {
        val picture = ImageDecoder.decodeBitmap(ImageDecoder.createSource(File(file.path))) { decoder, _, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        val written = jpeg.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 92, it) }
        picture.recycle()
        if (!written) throw IOException("the picture could not be written")
    } catch (e: IOException) {
        Log.w(Native.TAG, "a HEIC picture is kept as it was sent", e)
        jpeg.delete()
        return file
    } catch (e: OutOfMemoryError) {
        Log.w(Native.TAG, "a HEIC picture is kept as it was sent", e)
        jpeg.delete()
        return file
    }
    File(file.path).delete()
    return SharedFile(jpeg.path, name, "image/jpeg")
}

private val Heic = Regex("\\.hei[cf]s?$", RegexOption.IGNORE_CASE)

/** What the JPEG of the picture [name] of the type [mime] is called, or `null` if it is no HEIC. */
internal fun jpegName(name: String, mime: String): String? = when {
    !mime.startsWith("image/hei") && !Heic.containsMatchIn(name) -> null
    name.isEmpty() -> name
    else -> name.replace(Heic, "") + ".jpg"
}
