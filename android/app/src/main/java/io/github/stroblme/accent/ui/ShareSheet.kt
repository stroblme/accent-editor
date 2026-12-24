package io.github.stroblme.accent.ui

import android.graphics.ImageDecoder
import android.net.Uri
import android.text.format.Formatter
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.stroblme.accent.ShareModel
import io.github.stroblme.accent.ffi.SharedFile
import io.github.stroblme.accent.ffi.To
import io.github.stroblme.accent.files
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * What is shared, the vault it goes to and where in it. Nothing is written until Add, and every
 * other way out is [onDone]; [onAccent] opens Accent where it has to be set up first.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ShareSheet(model: ShareModel, onAccent: () -> Unit, onDone: () -> Unit) {
    // The sheet stays while the share is written, to say how that went.
    val sheet = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { it != SheetValue.Hidden || !model.writing },
    )
    ModalBottomSheet(onDismissRequest = onDone, sheetState = sheet) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = Gutter),
        ) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = Gutter),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Add to notes", Modifier.weight(1f), style = MaterialTheme.typography.titleLarge)
                VaultMenu(model)
            }
            Preview(model)
            val blocked = model.blocked
            if (blocked == null) Places(model) else Said("$blocked Share this again once that is put right, as it is not kept.")
            model.problem?.let { Said(it, MaterialTheme.colorScheme.error) }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(onClick = onDone, enabled = !model.writing) { Text("Cancel") }
                when {
                    blocked != null -> Button(onClick = onAccent) { Text("Open Accent") }
                    else -> Button(onClick = { model.add(onDone) }, enabled = model.ready() && !model.adding) {
                        Text(if (model.adding) "Adding…" else "Add")
                    }
                }
            }
        }
    }
}

@Composable
private fun Said(text: String, colour: Color = MaterialTheme.colorScheme.onSurface) =
    Text(
        text,
        Modifier.padding(horizontal = Gutter, vertical = 8.dp),
        style = MaterialTheme.typography.bodyMedium,
        color = colour,
    )

/** The vault the share goes to, and the others in a menu where there are any. */
@Composable
private fun VaultMenu(model: ShareModel) {
    val root = model.root ?: return
    if (model.vaults.size == 1) {
        Text(
            File(root).name,
            Modifier.padding(vertical = 14.dp),
            style = MaterialTheme.typography.labelLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        return
    }
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick = { open = true }, enabled = !model.adding) { Text("${File(root).name} ▾") }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            model.vaults.forEach { vault ->
                DropdownMenuItem(
                    text = {
                        Column {
                            Text(File(vault).name)
                            Dim(vault, overflow = TextOverflow.MiddleEllipsis)
                        }
                    },
                    onClick = {
                        open = false
                        model.choose(vault)
                    },
                )
            }
        }
    }
}

@Composable
private fun Dim(text: String, lines: Int = 1, overflow: TextOverflow = TextOverflow.Ellipsis) = Text(
    text,
    style = MaterialTheme.typography.bodySmall,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    maxLines = lines,
    overflow = overflow,
)

/** What is shared: a page's title and site, a text's first lines, and the files. */
@Composable
private fun Preview(model: ShareModel) {
    val (text, title) = model.share
    val link = model.link
    Column(
        Modifier.fillMaxWidth().padding(horizontal = Gutter, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        when {
            link != null -> Column {
                val site = Uri.parse(link).host ?: link
                Text(title.ifBlank { link }, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Dim(site)
            }
            text.isNotBlank() -> Text(text.trim(), maxLines = 3, overflow = TextOverflow.Ellipsis)
        }
        if (model.share.files.isNotEmpty()) Files(model)
        if (text.isBlank() && model.share.files.isEmpty()) Text("There is nothing here Accent can add.")
    }
}

private val ThumbWidth = 96.dp
private val ThumbHeight = 54.dp

/** The shared files: up to two of the pictures among them, and one file's name or how many. */
@Composable
private fun Files(model: ShareModel) = Row(
    Modifier.fillMaxWidth().heightIn(min = ThumbHeight),
    horizontalArrangement = Arrangement.spacedBy(12.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    val copied = model.files
    val count = model.share.files.size
    copied.orEmpty().filter { it.mime.startsWith("image/") }.take(2).forEach { Thumb(it) }
    Column(Modifier.weight(1f)) {
        val name = copied?.singleOrNull()?.takeIf { count == 1 && !model.pictures }?.name.orEmpty()
        val many = when {
            !model.pictures -> files(count)
            count == 1 -> "1 picture"
            else -> "$count pictures"
        }
        Text(name.ifEmpty { many }, maxLines = 2, overflow = TextOverflow.Ellipsis)
        val size = Formatter.formatShortFileSize(LocalContext.current, copied.orEmpty().sumOf { File(it.path).length() })
        Dim(
            when (copied?.size) {
                null -> "Reading…"
                count -> size
                0 -> "Not read"
                else -> "$size, ${copied.size} of them read"
            },
        )
    }
}

/** [file] drawn small, its place kept while it is read and given up where it cannot be. */
@Composable
private fun Thumb(file: SharedFile) {
    val read by produceState<Result<ImageBitmap>?>(null, file.path) {
        value = withContext(Dispatchers.IO) { runCatching { thumb(file.path) } }
    }
    val place = Modifier.size(ThumbWidth, ThumbHeight).clip(MaterialTheme.shapes.small)
    val picture = read ?: return Spacer(place)
    picture.onSuccess {
        Image(it, contentDescription = null, modifier = place, contentScale = ContentScale.Crop)
    }
}

/** The picture at [path], read no larger than its place on the sheet needs. */
private fun thumb(path: String): ImageBitmap =
    ImageDecoder.decodeBitmap(ImageDecoder.createSource(File(path))) { decoder, info, _ ->
        decoder.setTargetSampleSize(maxOf(1, minOf(info.size.width, info.size.height) / 200))
    }.asImageBitmap()

/** Where the share can go: each dated note, then a place of its own. */
@Composable
private fun Places(model: ShareModel) {
    val places = model.places ?: return Box(Modifier.fillMaxWidth().height(144.dp))
    Column(Modifier.selectableGroup()) {
        places.forEach { place ->
            val how = when {
                model.share.files.isEmpty() -> if (model.link != null) "a line at its end" else "at its end"
                model.pictures -> "shown at its end"
                else -> "linked at its end"
            }
            val name = if (places.size == 1) "Today's Note" else File(place.template).nameWithoutExtension
            Choice(name, "${place.note} · $how", model, To.Day(place.template))
        }
        val (name, what) = when (val alone = model.alone) {
            To.Clip -> "New clip" to "a note of its own"
            To.Files -> "Only the files" to
                if (model.share.text.isBlank()) "no note is changed" else "the text is left out"
            else -> "New note" to "a note of its own"
        }
        Choice(name, what, model, model.alone)
    }
    if (model.share.files.isNotEmpty()) FilesGoTo(model)
}

@Composable
private fun Choice(name: String, what: String, model: ShareModel, to: To) = Row(
    Modifier
        .fillMaxWidth()
        .selectable(model.to == to, enabled = !model.adding, role = Role.RadioButton) { model.to = to }
        .padding(horizontal = Gutter, vertical = 8.dp),
    horizontalArrangement = Arrangement.spacedBy(Gutter),
    verticalAlignment = Alignment.CenterVertically,
) {
    RadioButton(selected = model.to == to, onClick = null)
    Column {
        Text(name)
        Dim(what, overflow = TextOverflow.MiddleEllipsis)
    }
}

/** The folder the files go to, and the way to another. */
@Composable
private fun FilesGoTo(model: ShareModel) {
    var changing by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = Gutter),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Dim("Files go to")
            val folder = model.goesTo().ifEmpty { "The top of the vault" }
            val beside = model.folder.isEmpty() && model.places.orEmpty().isNotEmpty()
            Text(if (beside) "$folder, beside the note" else folder, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
        }
        TextButton(onClick = { changing = true }, enabled = !model.adding) { Text("Change") }
    }
    if (!changing) return
    var folder by remember { mutableStateOf(model.folder) }
    AlertDialog(
        onDismissRequest = { changing = false },
        title = { Text("Files go to") },
        text = {
            OutlinedTextField(
                value = folder,
                onValueChange = { folder = it },
                label = { Text("Folder in the vault") },
                supportingText = { Text("Empty is beside the note, ./name a folder beside it.") },
                singleLine = true,
                shape = MaterialTheme.shapes.large,
            )
        },
        confirmButton = {
            TextButton(onClick = {
                model.keepFolder(folder)
                changing = false
            }) { Text("Save") }
        },
        dismissButton = { TextButton(onClick = { changing = false }) { Text("Cancel") } },
    )
}
