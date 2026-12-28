# Android app

Install the APK from the [Accent releases](https://github.com/stroblme/accent-editor/releases), or use Obtainium to follow them.
The Android app works with a folder of files on your device, like a desktop [vault](vaults.md).
Choose that folder on first launch and allow file access when asked.
If you keep a vault on several devices, sync its folder with a separate app such as Syncthing.

The start screen lists the vaults you opened before.
Swipe one sideways to take it off the list, and tap **Undo** if you change your mind.
Its files stay on your device, so you can choose its folder again later.

## Find your way around

Tap **Browse** to open Search, Files, Tags, Links and Command.
Swipe between them or tap their chips.
Search finds text in the vault, while Files finds names and folders.
Search accepts the same [words and qualifiers](search.md#narrow-a-search) as the desktop.
Tap a tag in a note to see its notes in Browse.
Links shows which notes link to the document you are reading.
On a note, its arrow button switches to the files that note links to.
**Graph** beside it shows how the whole vault is linked (see [below](#see-the-graph)).
Command includes **New Note**, **Find** and **Print…** when they apply.
**New from Template…** and **Today's Note** use the vault's [templates](notes.md#templates).

## See the graph

Tap **Graph** on the Links page, or **Show Graph** in Command, to see your files and the links between them.
The file you are reading is marked in the accent colour.
Drag to move around, and pinch to zoom until the names appear.

Tap a file to light it with its links.
**Open** then opens it, and Back returns to the graph.
**Show Its Links** leaves only that file and the files linked with it, and Back returns to the whole vault.

## Read and write

A [note](notes.md) opens as a rendered page.
Tap **Edit** to work on its Markdown, then **Done** to read it again.
Org notes also open rendered and can be edited in their own syntax.
Paste a web address over selected text to turn it into a link.
Formatted text from another app is pasted as Markdown, and **Paste as plain text** in the same menu leaves its formatting out.
For a [saved search](search.md#saved-searches), tap **Show Results** to open its query in Browse.
Tap a link to follow it, or tap an image to open it on its own screen.
You can pinch to zoom an image and use **Invert** if its colours are hard to read.

## Add from other apps

Share a link, some text, pictures or a PDF from another app and choose **Accent**.
A sheet shows what you are sharing and which vault it goes to.
Tap the vault's name to choose another one.

**Today's Note** adds it to the end of the day's note, which needs a [template](notes.md#templates) with a dated destination.
If you have several of those, each one is listed under its own name.
You can also choose **New clip** for a link, **New note** for text or **Only the files** for pictures and PDFs.
Tap **Add** to write it to the vault, or **Cancel** to leave everything as it was.

Shared files go beside the note.
Tap **Change** to choose another folder, which Accent remembers for that vault.
A HEIC picture is saved as a JPEG, so that both apps can show it.
A link is saved with its title and address, since the Android app does not go online.

## Read PDFs

A PDF's bar offers **Find**, **Contents** for bookmarks and **Invert** for its colours.
Pinch to zoom, then drag to pan a zoomed page.
Long-press a word to select it, and move the handles to extend the selection.
Choose **Copy link** to paste a passage link into a note; that link makes a highlight in the PDF.
Tap a highlight to open its note, then press Back to return to the page.
A link into another PDF of the vault opens that file, and Back returns to it in the same way.
Use **Print…** in Command to print a note or PDF, or choose Save as PDF in Android's print screen.

Use **Compact PDF** in Command to make a PDF smaller by dropping what was deleted from it for good.

PDF drawing and page editing are currently available in the [desktop app](pdf.md).
The desktop app also edits [draw.io diagrams](diagrams.md) and provides [Git](git.md) tools.
