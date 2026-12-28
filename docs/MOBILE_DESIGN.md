# accent on Android — design rules

The [desktop principles](DESIGN.md) also apply on Android; this document covers phone-specific decisions.
Follow these rules where they differ from Material 3, using a flat layout and typographic hierarchy.

## Principles, restated for a phone

1. **One thing at a time:** show one document or its navigation, without splits, with the other open files waiting behind it as tabs.
2. **Flat pages:** use rows and sheets without cards, elevation or tonal containers; `ui/Theme.kt` maps container colours to the surface.
3. **Typographic hierarchy:** use size and weight for emphasis and the system accent for interaction.
4. **Touch for navigation:** reserve drawing for a stylus when PDF annotation tools are enabled.
5. **Reading by default:** open notes rendered and enter editing explicitly.

## Layout

### Vault picker

- A centred column: the name, one line of explanation, the permission if it is missing, one button, then Vaults as plain rows and Recent files under them as one row that scrolls sideways.
  Vaults lists the vaults last used first, each with a folder before its name and its path below it.
  A swipe sideways takes a vault off the list at once, and the `Snackbar` offers Undo, which puts it back in its old place (user decision 2026-12-28).
  The vault only leaves the list, while its files, its index and its tabs stay on the phone, so all of it is back once its folder is chosen again or one of its recent files is opened.
  Recent files lists the ten files opened last, in any vault or sent by another app, each by its name with its vault's name below it, or the folder it is in, so a file opens without its vault being opened first.
  They are plain text in the vault rows' style without a card or an icon, because a flat page has no tiles.
  A file from another app is listed only when it can be opened again, by its own path where all-files access reaches it and otherwise by a grant the sending app let Accent keep.
  A link of the sending app's own that offers neither is listed by a path spelled out inside it, once the file there has the name and size the app gives for it, and never by a name alone.
  A file whose path is gone, or whose grant was taken back, is left out when the screen is built.
  A tap on a vault's file opens the vault and then the file as a tab in front of the ones the vault was left with, and a tap on another app's file opens it as one sent by that app, with Back returning here.
  When it cannot be opened the `Snackbar` says why, and the entry goes only once the file is gone from its path or its grant was taken back, so a provider that is offline keeps it.
- A start from the launcher skips this screen for the vault opened last, straight onto its tabs, even when it was closed before the app was left, and Close Vault comes back to it.
  Once that vault is taken off the list, a start opens the one used before it, and this screen when none is left.
- A pick leaves it on the next frame, for the vault's own screen reading "Opening vault…" over the indeterminate bar while the core is still opening the index; a folder that cannot be opened comes back here and says why in a `Snackbar`.
  A picker that stays put after a tap reads as a tap that was lost.

### Browse

- A panel over what is being read, with the Search / Files / Tags / Links / Command chips and the query field at the foot of the screen, nearest the thumb.
  The desktop's nine sidebar panes and its palette collapse into it.
- The chips go from the whole vault to the one document and then to acting on it: what the notes say, what they are called, what they are about, what links to and from the one in front, what can be done.
  Five do not fit across a phone, so the row scrolls sideways under the thumb and keeps the lit chip on screen as the pages are swiped; the chip cut off at the edge is what says there is more.
  A scrolling row rather than shorter labels or icons, because each is the one word for its page and the platform's own chips scroll the same way.
- Search is the default: the tree until there is a query, then what the notes say.
  Files is the switcher — the recent files, then names ranked against the query — and Command the palette; both lay their rows out from the bottom up, so the best match is nearest the thumb, and both put the keyboard up when their page lands.
  Command lists what applies to the document in front, as the desktop's palette does (DESIGN.md, Palette): Find and Print… while a note or a PDF is, Compact PDF while a PDF is, Close Tab while any document is.
  Files lists the index's names at once, and the notes in the folders git ignores join when their walk lands, which during a start's first walk waits for that one to find the folders.
  The names are held and ranked on the core's side, so a key sends the query and gets the rows to show.
- The tree opens under the vault's name, as the desktop's Files pane does, and a chip at that row's end names the order it is listed in ("Name A–Z ▾") and opens the orders as a menu, file name or modified time each either way, with Folders Among Files under them (user decision 2026-11-10).
  The vault's name gives way to the chip on a narrow screen, so the chip is never cut.
  The phone keeps the sort per vault and Folders Among Files for every vault, apart from the desktop's session and config, which stay on their machine, and every vault starts at file name A to Z with its folders on top.
  The created orders are left out because the core reads no creation time on Android, where they would sort as the modified ones do.
- A link to nothing is listed dimmed under Material's `link_off` in place of its file's mark, and a tap on it says in the `Snackbar` that the file it links to is missing, as a click on the desktop does (DESIGN.md, Sidebar).
  An alias, a second path to a file the index holds once, is dimmed with Material's `link` after its name and opens by its own path as any file does.
  A row the index does not hold, such as a file in a folder git ignores, is dimmed alone, as the desktop's tree dims it.
- Every list here is the index's, so while the vault is still being read the start screen's bar runs under the title, without words (user decision 2026-11-03); a stopped walk drops the bar for a muted line saying what is not listed yet.
  Search and Files ask again as the walk reads more files, so a file it reaches turns up without the query being typed again, and a query that matched nothing says "Nothing found yet" until it ends.
  A query unanswered after 200 ms puts the bar up as well.
- Search reads the desktop's query language (DESIGN.md, Architecture), its text found as typed, and a query of qualifiers alone lists files with no line under them.
- A search hit opens its note marked by the page's own find on the text its row marks, which is the note's own spelling of what the query folds, its case and accents.
  Where that find cannot see what the index matched, in markup the page does not show or in a title, the note opens unmarked at its top instead of marked in the wrong place.
- A saved search in a note shows its query under a caption with a Show Results link, which opens Browse on Search with that query (user decision 2026-11-03).
- New from Template… and Today's Note are the commands that ask first: the Command page lists the templates they offer under the command's name in the accent, as a tag lists its notes, and the field narrows them.
  A pick makes the note there, or opens the one it made — a dated target asked twice in a day is the day's note — and Back returns to the commands.
  New from Template… offers every template that says where its notes go (`accent-target:`, as the desktop's does); Today's Note those whose destination is dated (`{{date…}}`), and goes straight to the day's note when there is one.
  With none to offer, either says so in a `Snackbar` instead.
- Tags is every tag with how many notes carry it, most used first and bottom-up as Files is, the query ranking them as it ranks names.
  A tap opens the tag on the same page: its notes by name and folder, from the top, under `#tag · N` in the accent, which a tap or Back takes back to the tags.
  A tag tapped in a note — a link in the accent, as the editor colours it — opens Browse on that page, its notes listed, as if it had been opened here.
- Links is the notes linking to the document in front — a note, a PDF or an image — once each, by name and folder under "Links to …", the desktop's Links section.
  On a note an arrow at the heading's end turns the list round to the files the note links to, under "Links from …", as the desktop's button does (user decision 2026-11-03): ↙ for the links coming in, where every opening of the panel starts, ↗ for those going out.
  Going out, each file is listed once in the order the note first names it, web links and the note's own headings left out, and a link nothing answers to is listed as the note it would make, underlined in a hairline at a quarter of the ink as the desktop's hint is; a tap on it makes that note, as Files does for one not created yet.
  One opened from here is one step from where the reader was: Back from it opens that document again where they left it — a note scrolled as it was, a PDF at its page, zoom and pan, an image fitted as it always opens.
  With nothing in front, or nothing linking, the page says so in a line where the rows would be.
- Tags and Links keep the keyboard down when they land: each is a list to read, as the tree is, and the field is there to narrow it.
- A handle at the top, and a pull down anywhere in it closes it.
  No Close button: Back already does that, and a second way out costing a corner of the screen is a corner spent twice.

### Tabs

- Every file opened from Browse becomes a tab of its own, a row of the tree, Search, Files or Tags as much as a note made there, and so does a file opened from the start screen's Recent files (user decision 2026-12-12).
  What the document in front leads to takes its place instead, whether a link, an image in a note, a highlight on a page or a row of Links, and Back from any but a note's link returns to it where the reader left it.
- A file that a tab already holds brings that tab forward where it was left, the front going behind it, so no file is ever open twice.
- The count of open tabs is a second segment of the Browse button, `Browse │ 3`, which opens the tabs over the document from the foot of the screen, as Browse comes up.
- They are listed as plain rows, each by its file's whole name with its folder under it, or the vault's name for a file at its root, the one in front at the foot in the accent and the others above it by when each was last used, as Files lists the recent files.
  A tap brings one forward, and ✕ at a row's end or a swipe sideways closes it.
  Close All and New Tab sit under the rows, and New Tab opens Browse over a blank page for the file to go in it.
- Back first returns to what the document in front was reached from, then closes its tab for the one used before it.
  After the last tab Back shows the vault's own screen and then leaves the app.
- A switch keeps where the reader was, a note's scroll and a PDF's page, zoom and pan, and starts the rest afresh, editing, a find, a selection and undo among them.
- A tab whose file a sync deleted or renamed goes once the app's return or a rescan finds it gone, the one in front with a line in the `Snackbar` saying why, unless it holds edits not yet written, which keep it open.
  Its banner's Keep mine then writes the note back, and its folder if that went too, as the desktop's Save over a deleted note does, while Use saved version lets the edits and the tab go with the same line.
  A tap on such a tab before then closes it and says why in the same way.
- A vault keeps its tabs on the phone, each where the reader left it, so they are back whenever it opens.
  It holds 20 at most (`MAX_TABS`), and past them the tab used longest ago closes without a word (user decision 2026-12-12).
- A PDF from another app keeps its own viewer outside the tabs, since it belongs to no vault, and a tap on the launcher's icon leaves it for the vault, as that viewer has no way back of its own.
  Its page colour runs on behind the status bar and the gesture strip, as every screen's does.

### Note

- Reading: the rendered note in a WebView, 16 dp side gutters, one thin bar over the top of it and, while a find is open, the find bar below.
  The page is loaded when the note, the palette or an image inverted in it changes, and at no other time: a WebView told to load again sends the reader back to the top, so a load of the note already in front puts them back where they were once it has been drawn, and so does Done, which builds the view again.
- A tapped link goes where the desktop preview sends it (`markdown::click`): a wikilink or a link to a vault file opens it, an anchor into the note scrolls there, a tag opens Browse on its notes, and an address the desktop hands to the system goes to whichever app opens it, on a tap only.
  A link out of the vault, by `../`, `~/` or an absolute path, says that what it names is outside the vault, since the app reads nothing there.
  A PDF's own links keep their shorter list (http, https, mailto, tel).
- A tapped task's box flips as on the desktop (`markdown::click_box`), an edit of the note's text that the autosave writes, and the box is a link to its line on the page because the WebView runs no script to hear a checkbox.
- An ebook reads as a note without Edit, its conversion read from the app's cache and written as a page off the main thread, its pictures served from the cache folder beside it (DESIGN.md, Ebook).
  A tap on one opens it on the image's screen as a note's does, and as it is no file of the vault its tab is the book's.
  The command palette's Convert to Note writes the note into the vault beside the book and opens it.
  Its page is set as the desktop's Book Layout sets one (DESIGN.md, Preview), on paper too, with a column of about 68 characters on a screen wide enough for it and pictures no taller than the screen under the bar less two lines (`bookCss`).
  Notes keep their page, as the switch for them is the desktop's alone.
- Editing: the same text with the same styling spans, markup visible and dimmed.
- A web address pasted over a selection makes the link the desktop makes, in one Undo step (DESIGN.md, Editing).
- Paste writes formatted text another app copied beside its plain text, a browser's or an office suite's, as the note's Markdown or org, as the desktop's `Ctrl+V` does (DESIGN.md, Editing).
  The plain text goes in where the HTML marks nothing, in a code block, the front matter or a table row, in a file that is no note, and where text is dropped.
  Paste as Plain Text puts the text in as it is, from the end of the text menu while the clipboard holds formatted text and with `Ctrl+Shift+V` at any time.

### PDF

- A column of pages with the note's bar drawn over them, not above them: a page is read at a zoom and an offset the reader chose, and chrome that takes layout space moves both each time it comes and goes.
- Back first retraces the jumps taken inside the document — a link followed, a bookmark picked — latest first, as the desktop's history does; with none left it leaves the document.
- The highlights the vault's notes make by linking into a passage (`[[paper.pdf#page=…&selection=…]]`) are painted over the page in the accent at 20 %, always, as on the desktop.
  A tap on one opens the note that makes it, marked at the text the link quotes, and Back from that note returns to the page, the zoom and the pan it was left at.
- Following such a link from a note opens the PDF on its page with the passage selected and brought to the middle of the screen, found as its highlight is, by the numbers while they cover the text the link quotes and else by that text, and a link neither finds opens the page.
- A link or a bookmark into another PDF (`/GoToR`) opens that file at the page or the named destination it gives, as on the desktop (DESIGN.md, PDF), and Back returns to the page, the zoom and the pan it was followed from.
  The path is read from the PDF's folder and never past the vault's, and a file, a page or a destination that is not there is said in the `Snackbar`.
  A PDF opened from another app has no folder to look in, so its links into other files say that it is not in a vault.
- Other readers' comments — what a mark in the file says (`/Contents`) — are read, never written, as on the desktop: pdfium paints their marks, and a tap on one that no link and no note's highlight takes shows every comment under the finger in an `AlertDialog`, titled by its author ("Comment" with none; "Comments" over several, each under its author), the text selectable to copy.
  Close, Back or a tap outside puts it away: a comment is text asked for, read and let go.
- A long press selects the word under the finger and the drag after it grows the selection; two accent handles then move either end, across a page break as readily as within a page — the desktop's drag in the platform's shape.
  The platform's floating toolbar offers Copy and Copy link.
  While a finger drags either end, the platform's text loupe shows that end's line above it, 100 by 48 dp at 1.25 times and rounded to the theme's 28 dp pill step as the device's dialogs are.
  It keeps to the middle of the line and within its ends as a text view's does, and goes once the finger lifts or runs more than half its width past the line.
  Onto another line it slides over 100 ms at an even pace, following the finger along the new line meanwhile, as the platform's text magnifier does (`Editor.MagnifierMotionAnimator`).
- Copy link puts the desktop's own link on the clipboard, `[[paper.pdf#page=N&selection=a,b,c,d|the quoted text]]`, one per page the selection covers, and pasting it into a note is what makes a highlight.
  A PDF opened from another app is named by the file name its provider gives, as the desktop names a file from outside a vault.
- A tap while text is selected lets the selection go and does nothing else.
- Find — the bar's or the palette's — searches the whole document a page at a time, from the page under the middle of the screen round to the one before it, lands on the first match at or after that page and steps round the ends; the matches are at the desktop's 30 %, the current one at 60 %.
  Its bar sits at the foot of the pages, as a note's does.
- Compact PDF is a palette command, listed while a PDF of the vault is in front, and writes the file again without what it no longer shows (DESIGN.md, PDF).
  Its row is the name alone, as every command's is (user decision 2026-12-24), and the `Snackbar` says what it came to.
- A PDF that will not open says in place of its pages that the file is damaged, locked with a password or not a PDF, and pdfium's own reason goes to the log, as on the desktop.
- The annotation toolbar is off (`PdfScreen.ANNOTATIONS`) until its design settles: until then no tool can be picked and a finger only ever moves the page.

### Image

- An image file — from the files, the switcher, a link, or a tap on it in a note — opens on a screen of its own rather than as a note: the image fitted whole to the screen on the page colour, under the document's bar.
  A pinch zooms it, the WebView's own, and so does one finger after a double tap (Gestures), and Back from one tapped in a note returns to the note where it was left.
- It is drawn by the note's rule (Colour), and the bar's one action is Invert, which sends this file to the other theme's page for as long as the app runs, as a long press on the image in a note does.
  A photo in the dark theme, which the light page would show as it is too, goes onto the dark page instead.
- An image that will not open says in its place that the file is damaged or not an image.
  The WebView is asked, as it draws kinds nothing else in the app reads, so JavaScript is on there for that one question while the page itself may run none.
- A TIFF is not an image here (`imageKind`), unlike on the desktop: neither `BitmapFactory` nor the WebView reads one, so it opens as any other file, and an embed of one in a note, which the shared markdown makes an image, shows as one that did not load.

### Graph

- The whole vault's graph, the desktop's (DESIGN.md, Graph) with the files and links it shows by default, lies over the document in front as Browse does (user decision 2026-12-28).
  Graph at the end of the Links heading opens it, and so does Show Graph in Command.
- It opens fitted to the screen, the file being read in the accent under a ring, its links lit and everything else dimmed.
  A large vault starts as a blob to zoom into, and names come up beside the files as soon as their discs are large enough to tell apart.
  A small one is enlarged to 150 % at most, so a handful of files is not blown up to fill the screen.
- A name goes under its disc, or above or beside it where another name or disc is in the way, and one without room on any side is left out until a tap or a zoom.
  Where the discs crowd together, the lit and the best linked files are named over them all the same, one to fifty discs, as landmarks to zoom in by.
- A tap finds the nearest file within 24 dp and lights it with its links, and a strip at the foot of the screen names it with Open and Show Its Links.
  Only the lit files keep their names, as the others are faded too far to read.
  The Browse button makes room for the strip, and a file the strip would cover moves up out from under it.
  A tap on empty space lets the file go, or moves the chrome when none is lit.
- Show Its Links leaves the vault for that file and the files linked with it, fitted, which is where a finger has room.
  Every link there is one of that file's or joins two of the files, so nothing is lit before a tap, and the file being read is only marked.
  Asked again there for another file, it adds that file's links.
- Back goes from a file's links to the whole vault as it was left, and from there to the document.
  A file opened from the graph is a tab of its own, and Back from it returns to the graph as it was left.
- A note not written yet is a ring as on the desktop, and the strip offers Create in place of Open.
  Those join once a walk has run to its end, because telling them apart from notes in ignored folders waits for the walk to find those, and the graph would wait with it.
- No finger moves a file, since a graph on a phone is there to be read (user decision 2026-12-28).
  Finding in the graph, the switches for tags, images, unlinked files and arrows, and the Spread slider are the desktop's for now.

### Print

- Print… is a palette command, listed while a note or a PDF is in front.
  It opens the system's print UI, which paginates, picks the printer and offers Save as PDF, so there is no Export as… beside it.
- A note goes out as the desktop prints one: the text as typed, on the light page whatever the theme, links in the light theme's accent, images as their files are (no recolouring, no inversion), diagrams in mermaid's light theme.
  A WebView of its own that is never shown lays it out (`WebView.createPrintDocumentAdapter`), once its images are in and its diagrams drawn, so the page being read keeps its place and its marks.
- A PDF goes out as a copy of the document as it stands, its ink in and the notes' highlights written in as `/Highlight` annotations in that accent, each carrying the text it quotes (`PdfSession::copy_with_highlights`): the desktop's copy.
  The file itself gains nothing.

### Share

- Text, links, pictures and PDFs shared by another app go into the vault through a sheet over that app, which is in front again once the sheet is answered (user decision 2026-12-24).
  A selection of several kinds reaches Accent too, so any other file is taken as a PDF is.
- The sheet says what is shared, which vault takes it and where in it.
  The vault is the one opened last, with a menu of the others beside its name, and a share leaves their order as it was.
- Today's Note comes first, at its end, and is made from its template on a day that has none yet.
  With several dated templates each has a row under its own name.
  The last row is a place of its own, New clip for a link, New note for a text and Only the files for files.
- A link becomes a list item under its page's title, without its tracking parameters.
  Nothing is fetched, so a clip holds the title and the address alone, and the app needs no internet permission.
- A text stands as it was written.
  Its Markdown is escaped and only its web addresses are links, because another app's words must not tag a note, embed a file or run a search.
- A picture is shown in the note and any other file is linked.
  Both go beside the note until Change names another folder, which the phone keeps for each vault and reads as the desktop's attachment folder.
  A HEIC picture is saved as a JPEG, since neither app draws one.
- Nothing is written before Add, so Cancel, Back and a tap beside the sheet leave the vault as it was.
  The same share added again changes nothing, and the message then says it is already there.
- Without a vault, its folder or the permission, the sheet says what is missing, offers Open Accent and says that the share is not kept.

### Message

- A `Snackbar`, and a system toast after a share, whose sheet is gone by then.
  A state that needs a decision is an inline row above the content, not a dialog — except on the way out, where the row would go with the content: leaving a note over edits whose saving was paused asks the row's question in an `AlertDialog`, and over edits that could not be written (a disk error) asks whether to stay or leave without them.
- A failure says what could not be done and why, never an empty answer in its place: a list that says "nothing" when it could not be read tells the reader something false about their vault.
  Where it is said follows who asked: a list in Browse says it where its rows would be, an action the reader took says it in the `Snackbar`, and a refresh nobody asked for keeps what it had and logs why.

## Spacing and type

- Side gutter 16 dp everywhere, on every screen, at every width.
  Rows 56 dp.
- The scale is 4 / 8 / 16 / 24 / 32, and nothing between.
- Body text is the system's own size, the one the reader chose; everything else is measured against it: `headlineSmall` for a screen's title, `titleMedium` for a note's, `labelMedium` in the muted colour for anything secondary.
- Dividers are hairlines or absent: a list needs neither a box nor a rule to read as a list.
- One radius scale on the theme (`ui/Theme.kt`), 8 / 12 / 16 / 20 / 28 dp, and nothing rounds itself: Material's own starts at 4 dp, which on a flat page reads as a rectangle somebody failed to round.
  A query field is the 20 dp step, a floating button the 28 dp one, past half its height, which is what makes a pill a pill.

## Gestures

Provide a visible control for each action that otherwise depends on a gesture.

| Gesture | What it does | Its visible twin |
|---|---|---|
| Pull the panel down | Closes Browse or the tabs | The handle at its top |
| Swipe across the panel | Steps between Search, Files, Tags, Links and Command | The chips, which travel with it |
| Tap the content | Puts the chrome up or takes it down | — |
| Scroll on | Takes the chrome down; scrolling back brings it up | — |
| Pinch on a page | Zooms a PDF, 1× to 8× (less on a viewport wider than 4095 px), around the point between the fingers | — |
| Drag on a zoomed page | Pans it, both axes at once | — |
| Tap a highlight on a page | Opens the note whose link makes it; Back returns to the page | The highlight |
| Tap another reader's comment on a page | Shows it with its author in a dialog | The mark pdfium paints |
| Back on a tag's notes | Returns to the tags | The tag's heading |
| Swipe a tab's row sideways | Closes that tab | ✕ at the row's end |
| Swipe a vault's row sideways | Takes it off the start screen's Vaults, with Undo in the `Snackbar` | — (user decision 2026-12-28), and Remove from Vaults among the row's actions in TalkBack |
| Tap a tag in a note | Opens Browse on that tag's notes | The tag, in the accent |
| Tap a task's box in a note | Opens a done box and ticks an open or in-progress one | The box |
| Long press on a PDF page | Selects the word under the finger; a drag grows it, and the handles move either end | The handles and the floating toolbar it raises |
| Long press on a note | Selects the text under the finger with the WebView's own handles, as a page of prose does everywhere else on the platform | The handles it raises |
| Tap an image in a note | Opens it on its own screen, to zoom and invert; an image inside a link follows the link | The image |
| Long press on an image in a note | Inverts its colours against the recolouring rule, until the app is closed | Invert on the image's own screen, a tap away |
| Pinch on an image | Zooms it, the WebView's own | — |
| Tap a file in the graph | Lights it with its links and names it in the strip | The strip, and Links in Browse |
| Drag or pinch on the graph | Moves it and zooms it, from the whole graph up to 400 % | — |
| Double tap and drag on a page, an image or the graph | Zooms about the second tap as the finger moves, down in and up out, within the pinch's limits, as Google Maps does | — |

- Use the WebView hit test for image taps and long presses; an image inside a link follows the link on tap, while a long press inverts a still image.
  Elsewhere, a tap toggles chrome and a long press selects text.
- Pull Browse down from a stationary list to close it; a list drag that reaches its edge must stop before a second pull can close the panel.
  Back also closes it.
- Open Browse with its floating button, and the tabs with the count beside it, which hide with the chrome or keyboard; avoid an undiscoverable edge gesture.
- Feed both axes of PDF panning to one gesture handler so diagonal drags follow the hand.
- Zoom with one finger only once the second press of a double tap has moved past the slop, so a plain double tap stays two taps (`oneFingerZoom`).
  The first tap still moves the chrome, since waiting to see whether a second follows would delay every tap.
  On a page the drag is a pinch that never pans.
  The image's WebView offers no double-tap zoom on a page fitted to the screen, so the drag goes to `WebView.zoomBy`, which zooms about the view's centre, and a scroll puts the second tap back under the finger.
- During a pinch, scale the page layer without relaying out the column; commit the zoom on release while keeping the point beneath the fingers fixed.

## The document

- Notes, PDFs and images use the same `DocumentBar` (`ui/Common.kt`).
- Overlay the bar on reading content (`DocumentFrame`) so showing it does not change the reader's scroll or zoom position.
  A note's page and a PDF's column start a bar's height down, so the first line sits below the bar and that room scrolls away as the bar goes.
  A jump to a heading, a page or a bookmark lands that far down as well.
  On an image a tap can hide the bar where it covers the top of the picture.
- Let the document fill that frame to its edges, since an inset one is cut off short of the screen and shows a band of page colour above and below it once the bar fades.
- Keep the editor's persistent bar outside its scroll area and place decision banners above it.
- The bar's button is a note's Edit and Done.
  A PDF's are Find and Contents, the document's bookmarks; on a file with none, Contents is there and disabled: a gap where a control belongs is worse than a control that says it has nothing to offer.
  A PDF's third, and an image's one, is Invert, disabled on an animation, which is never recoloured.
- The bar's overflow, Material's three dots at 24 dp on a 48 dp target, opens Details in a sheet: file size and modified time, then the note's counts,
  the PDF's page and document information, or the image's dimensions and format.
- A PDF or an image that will not open keeps its bar over the reason, so its name still shows and Details still opens, with an image's Invert disabled and none of a PDF's three buttons.
- Fill the Invert button with the accent while active (`BarToggle`).
- Apply window insets once: the vault screen owns them for its PDF; a PDF opened from another app owns its own.

## Chrome

- Hide the document bar and Browse button, its tab count with it, on forward scroll; restore them on reverse scroll or tap, and hide Browse while the keyboard is up.
  Share this state through `Chrome` (`ui/Common.kt`).
- A jump to a heading in a note, in the same note or another, is no scroll of the reader's, so it brings the bar up and leaves it there, as Back and a PDF's Contents do.
- Two things never fade: the bar while the editor is open, Done being the only way out of it; and the content, a message, or anything holding a decision.
- The strip that names a file in the graph takes the Browse button's place for as long as it is there.
- A note's find bar is the exception to the keyboard rule: it stays while the keyboard is up, the keyboard being what it is for, and the Browse button goes instead, so the vault's search and the page's find are never on screen together.
  It takes its space from the note rather than lying over it — a bar across the last lines would cover the match it just found — and Back puts it away, as Back closes the panel.
- Use 200 ms for arrivals and 150 ms for departures or sideways steps (`ui/Common.kt`), with deceleration on entry and acceleration on exit.
- Respect the platform animator scale; Compose already disables these animations when the system does.

## The launcher icon

- The desktop logo (`data/icons/logo.svg`) as an adaptive icon, its white paper the background layer.
  Its shapes are strokes, so the vector drawable carries `strokeColor` and `strokeWidth` rather than fills, and the group is scaled to half size so the whole art fits inside the circle a mask may cut.

## Colour

- Use Material You's `primary` for links, the caret, selection and default ink.
- Match the desktop page and ink: `#333338` on `#ffffff` in light, `#ebebeb` on `#1d1d20` in dark (`apps/gtk/src/theme.rs`).
  Derive secondary text and borders from that ink; keep the page free of wallpaper tint.
- The one departure is a conflict block git left in a note, whose sides the rendered view boxes as the desktop's preview does, in its green and blue mixed with the ink by its numbers (`conflictTints`): a conflict's two sides have to read as two, and as they do on the desktop.
- Use Material You's `primary` for the Browse button, as for the app's other primary actions (user decision 2026-11-03).
- A PDF is recoloured in a dark theme as on the desktop: the document's paper lands on the app's surface and its ink on the app's text, each pixel keeping its chroma, so a coloured figure stays coloured.
  Invert in its bar turns that round for the file, as an image's does below.
- Recolour document-like still images and SVGs in notes and the image screen; leave photos, animations and rasters over 64 MP untouched.
  Invert places one file on the opposite theme's page until the process ends, without changing it on disk, and a photo in the dark theme, which the light page would leave alone too, on the dark page (`imageTheme`, the desktop's rule).

## Architecture

The shared architecture is in [DESIGN.md](DESIGN.md).

- **Scope**: read the vault, make small edits, link PDF passages from notes, open PDFs from other apps through `ACTION_VIEW` without a vault, and add what other apps share to a note.
  PDF annotation tools remain disabled pending their toolbar design.
- **Storage**: all-files access (`MANAGE_EXTERNAL_STORAGE`) and real paths, distributed as the per-ABI APKs a tagged release carries (`release.yml`), Play optional — the Storage Access Framework is 25–50× slower and cannot see a Syncthing folder that already exists, and Play allows the permission only behind a declaration.
- **The ffi** lives in `crates/api/src/ffi/` behind the `android` feature, core types declared with `#[uniffi::remote]` — one façade, and no mirrored definitions to keep in step.
- **`android/ffi` is a cdylib of its own** — `accent-api` as one would make every desktop build link a shared object nobody loads, and the static musl server build refuses cdylibs.
- **Text offsets become UTF-16 in the ffi** — the core counts bytes and Kotlin UTF-16, and a span in the wrong unit lands beside the word.
- **A colour crosses as one `u32`** (`0xRRGGBBAA`) — uniffi carries no arrays, and it is how Android spells a colour.
- **No watcher**: use `Vault::open_unwatched` and rescan when the app resumes, unless the walk is paused; inotify loses events on emulated storage.
  A resume while a walk runs is remembered for one more walk after it, because the running one may be past the folder a sync wrote to.
  App writes still update the index.
- **Index storage**: keep the index in `noBackupFilesDir` so Android does not evict it as cache.
- **First index**: let the reader in while the walk commits batches; show the scan count until its first batch is written.
  Stopping pauses the walk, including resume rescans.
- **Later starts**: offer Browse as soon as the index an earlier walk left lists the vault's root, with this start's walk going on behind it.
  A row may be stale until that walk reaches it, and opening a file gone since says so.
  Files shows the index's names first, and the notes in ignored folders and the ones not created yet follow, as telling those apart reads the disk.
- **Lists of the whole vault have a connection of their own**: the switcher's names and the tags are read on the graph's connection to the index, so a folder or a note opens while they are being read.
- **Foreground indexing**: hold an `IndexingService` of type `dataSync` while walking, with a quiet, ongoing progress notification that returns to the app when tapped.
  Stop the service when the walk ends or pauses; no notification permission is required for the service to run.
- **PDF rules**: use the shared core for highlights, links and annotation data; Compose handles gestures and drawing.
- **A page zoomed past 8 Mpx is drawn as one tile of the screen**, drawn again every 180 ms while a pan or fling moves it, over the page's fit-width render stretched to the zoom, so the edge the screen reaches before its tile is blurred, as on the desktop, and never blank.
  That stand-in comes from the page cache, or is rendered once after the tile when the cache has let it go, and costs one fit-width bitmap per page on screen.
- **The graph is settled by the core and drawn here**: `GraphSession` (`ffi/graph.rs`) holds the desktop's model and layout, and hands over links and places as bytes, as a list of numbers would cross one by one.
  An answer that changes nothing on screen comes back empty, so a rescan sets nothing moving.
  The layout steps off the main thread, a frame's time a step at the least, and the picture follows as fast as it is drawn.
  Up to 3,000 files and links are drawn every frame, while a larger graph is drawn into a bitmap off the main thread, which a pan or a pinch moves until the next one is there.
  Panning the generated vault's 7,702 files and 48,808 links takes the main thread 1.3 ms a frame at the median and 3 ms at the 90th percentile once zoomed in, and 2.4 and 6.1 ms fitted with a file of 654 links lit (AMCOMP emulator, release, load 14–21, 2026-12-28).
  At load 25–45 its first answer took 4 to 8 s there, and it had settled 13 to 20 s after it was opened.
  Each vault's graph keeps its places, zoom and tapped file while the app runs, so it opens again as it was left without settling, which costs 18 MB for that vault.
- **An ebook is converted into `cacheDir/books`**, which Android empties under pressure, so a book there is converted again when it is opened next, and a book read since the vault opened is kept from the cache's own pruning (DESIGN.md, Architecture, Ebooks).
- **A PDF from another app is read from a copy** in `cacheDir/pdf`, deleted as soon as the core has it open, so the document never sits in memory whole and the session reads its own file until it closes.
  The provider's descriptor is not read directly, because a pipe has no offsets to read at and the write-back truncates the file pdfium would be reading.
- **A share is written on the disk without opening the vault** (`ffi/share.rs`), so it waits for no index.
  A vault open on that folder is told which files were written (`Vault::heard`), and search finds them at once or as soon as a running walk ends, while a closed vault finds them on its next walk.
  A note is saved against the etag it was read with and read again when it changed, and the files copied for it go again if it cannot be saved.
  A file already there with the same bytes is used in place of a copy.
- **`ShareActivity` is a task of its own**, which waits in Recents until it is answered and survives the process being killed, while the launcher still leads to the vault.
- **A shared file is copied into `cacheDir/share` while the sheet stands**, because the right to read it ends with the sheet.
  A copy ends at 500 MB or half the free space, and Cancel closes its stream, which frees a read the sending app never answers.
- **A share cannot reach past what its sender may read**.
  Accent reads every file on the phone, so it refuses a `file:` address, and from Android 15 the system refuses a sender without access to the file it names (`requireContentUriPermissionFromCaller`).
- **A tab is a descriptor** (`Tab`), a file's path and the place the reader left it, and only the front is composed, made again from its descriptor on a switch, through the path Back from a backlink takes.
  A PDF holds a pdfium session, an executor and a page cache of an eighth of the heap, and a note's editing runs on one buffer and its autosave, so several kept composed would cost memory and a second writer.
  Each vault's tabs are kept in the `tabs` preferences by its root, apart from the desktop's sessions, the way back from each kept only while the app runs.
- **Recents are Android-local** (`Recents.kt`, `SharedPreferences`); vault and file, note and command history is kept separately from desktop window sessions.
  Recent files keeps each vault's file by the vault's root and its path in it, since the switcher's notes are kept by their paths alone and cannot say which vault they are in.
  A file a resume's rescan finds new, a sync's or a download's, counts as used in Files as on the desktop (`Event::FilesUsed`), and since one rescan is one burst, more than ten found together count as none.
- **The rendered view is a `WebView`** over the vault's `to_html` for the note's syntax (`note::Syntax`, an `.org` file's org, its styling spans too), its formulas read after the vault's `preamble.sty`, with the desktop's `accent://` scheme and generated CSS — it is the only thing on the platform that draws MathML.
- **Mermaid**: serve the shared bootstrap (`vendor/mermaid/bootstrap.js`) and library at `accent://app/`, and of the notes enable JavaScript only in those with Mermaid fences.
  A fresh Content-Security-Policy nonce allows only app scripts; keep the JavaScript interface, file access and network access off, and allow requests only for vault images and the app assets.
  Use Mermaid's strict security level so labels are sanitized and click handlers are dropped.
- **Images**: `ui/Images.kt` serves animations unchanged, classifies still rasters from a 512 px copy, applies EXIF orientation, and recolours document-like images at up to 2048 px before serving a PNG.
  SVGs receive the core's colour filter, which the note and image WebViews both render.
  Clear their shared image cache when the palette or inverted-file set changes.
- **An embed resolves as on the desktop**: the path the note spells if a file is there, otherwise where the index places the name (`Vault::asset`), inside the vault or not at all.
- **The editor is `BasicTextField(TextFieldState)`** with a styled `OutputTransformation` — the only field that is not deprecated, and `TextFieldBuffer.addStyle` is where the core's spans go.
- **Wet strokes**, currently unreachable while the annotation toolbar is disabled, use a Compose `Canvas` path committed on release.
- **minSdk 31** — where Material You reads the system colours the accent comes from.
- **The release build is minified** (`app/proguard-rules.pro`) — unminified, Compose's dex was two thirds of the APK.
  What JNA reaches by name is kept by what it is — JNA itself, every `Structure`, every `Callback`, every `native` method — rather than by package, so the bindings' own Kotlin shrinks with the rest.

## What is not here, and why

- Git, language servers, ghost text, word suggestions, remote vaults, the terminal, the draw.io editor, splits, comparison, Replace All, the minimap, focus levels and presentation mode remain desktop features.
  A Typst source opens as text, and the PDF the desktop builds from it opens as any other PDF (user decision 2026-11-07).
  Add a phone feature only when it helps read the vault, make a small edit or work with a PDF.
- A clip made on the phone does not fetch its page, which would take the internet permission for the one feature that needs it (user decision 2026-12-24).
- Deferred features include a native Compose renderer in place of the WebView, a separate Export Highlights command, and the desktop PDF drawing tools, including Text, Select and pictures.
