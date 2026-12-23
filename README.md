# ShelfCraft

**Sort your photos fast, where they are, without an account and without sending anything online.**

ShelfCraft is a native photo library app written mostly in Rust (egui), for macOS on Apple Silicon. It indexes photos in their own folders, never locks them into a library of its own, and lets you cull, rate and tag them from the keyboard. Ratings, labels and keywords go to XMP files next to the photos, so that other apps can read them.

*[Lire en français](README.fr.md)*

Version 1.0.0. Independent project, following the conventions of the ArtCraft suite, not affiliated with ArtCraft.

---

## Nothing changes without your approval

Culling, rating, searching and comparing never modify a photo. Four actions touch your files, only when you ask: sorting, renaming, writing into photos (rotation or ratings) and moving duplicates to the Trash. Each one:

- shows what it will do and waits for a confirmation, which tells you how many files are involved;
- is noted in a log and can be undone as a whole, even after a restart;
- replaces and erases no file: whatever has to go is moved to the Trash;
- never recompresses an image.

For your photos, the app only writes here:

| What | Where |
|---|---|
| Catalog, backups and settings | `~/Library/Application Support/ShelfCraft` |
| Thumbnails and previews (rebuilt if deleted) | `~/Library/Caches/ShelfCraft` |
| `.xmp` files | next to rated photos |
| Copies made by an import | in the folder you choose, never replacing a file |
| Sorted photos | in the folders given by your rules, or chosen by hand |
| Orientation and ratings, if you ask | inside the photos themselves (JPEG, TIFF, DNG, HEIC) |
| Framed images | in the folder you choose on export, under a free name |

Automated tests compare the hash of the photos before and after, and kill the app at every step of every operation.

## What the app does

- **Formats**: RW2, CR2, CR3, DNG, HEIC, JPEG, PNG, TIFF. RAW files are shown with the JPEG preview stored in the file; ShelfCraft does not develop them.
- **Folders in place**: add a folder and its subfolders follow. Changes made in the Finder or by another app show up by themselves.
- **External disks**: recognized by their identifier, not their name. An unplugged disk keeps its photos, thumbnails and ratings on screen; pending XMP files are written when it comes back.
- **Import**: cards and disks you plug in, with verified copies, optional subfolders and renaming (see below).
- **Sorting by rules**: “if… then…”, with a simulation, a log and undo (see below).
- **Batch work**: renaming, rotation and ratings inside files, duplicate search (see below).
- **Frames**: a border and the shooting settings around the photo, for social media or a website (see below).
- **Views**: grid, loupe with zoom, side-by-side comparison with linked zoom, survey of several photos, full screen, filmstrip.
- **Collections**: albums, sets, smart collections that fill themselves, quick collection (see below).
- **Stacks**: a RAW and its JPEG of the same name are grouped; `⌘G` stacks the photos you choose.
- **Panels**: move, stack, tab, collapse or detach them, with workspaces you can save.
- **Keyboard culling**: Lightroom Classic shortcuts, customizable. Digits need no Shift on an AZERTY keyboard.
- **Filters and sorting**: rating, flag, color, type, camera, lens, keyword, dates, and a search across everything: name, keywords, camera, lens, folder, collections.
- **History**: ratings, flags, colors, rotations and keywords can be undone with ⌘Z, including those set by an AI agent.
- Interface in French and English; dark, light or system theme.

The app starts in French. To switch: « Préférences… » (`⌘,`) › « Général » › « Langue de l'interface ».

### Main shortcuts

On first launch, a short welcome offers the language, the theme, a first folder and these shortcuts. You can find it again in the “Help” menu.

| Key | Action |
|---|---|
| `⌘/` | cheat sheet of all shortcuts |
| `P` `X` `U` | pick, reject, remove flag |
| `1` to `5`, `0` | stars, no stars |
| `6` `7` `8` `9` | red, yellow, green, blue |
| Caps Lock | while on, moves to the next photo after each rating |
| `G` `E` `C` `N` `F` | grid, loupe, compare, survey, full screen |
| Tab, `F7` `F8` | hide all panels, left ones, right ones |
| `I` | info on the photo: set 1, set 2, none |
| `B` | add to or remove from the quick collection |
| `⌘G` `⇧⌘G` `S` | stack, unstack, expand or collapse |
| Space, `Z` | open then zoom, 100% zoom |
| `⌘[` `⌘]` | rotate |
| `⌘K` | add keywords (`Place\|Paris` makes a hierarchy) |
| `⌘F` | search everywhere (Escape takes you back) |
| `⇧⌘I` | import photos |
| `⇧⌘R` | sort by rules |
| `⇧⌘M` | move to a folder |
| `F2` | rename files |
| `⇧⌘D` | find duplicates |
| `⇧⌘F` `⇧⌘E` | frames, export frames |
| `⌘Z` `⇧⌘Z` | undo, redo |

The full list is in “Help › Keyboard shortcuts…”.

## Organizing

**Collections.** A photo can be in several collections; its file does not move. To fill one, drag photos onto its name, or right-click them. `Delete` removes a photo from the collection on screen, never from the disk. A smart collection gathers the photos that match its criteria, such as “5 stars, Lumix, since January”: it starts from the current filters. “File › Export collections…” saves them to a JSON file you can read on another Mac.

**Stacks.** A collapsed stack shows its cover: rating it rates only that photo. Expand the stack to rate the others. To stop grouping RAW files with their JPEGs: “Photo › Stacks”.

**Compare (`C`).** The select is on the left, the candidate on the right. `←` `→` change the candidate, `↑` makes it the select, `↓` swaps them. The framed photo gets the ratings.

**Survey (`N`).** Every selected photo on screen. The cross removes one from the survey.

**Panels.** Drag a panel by its tab to move it. Four workspaces are provided: Default, Culling, Organizing, Frames. The menu at the top right saves others and resets one you have rearranged.

## Importing from a card or a disk

Plug in a card or a disk and ShelfCraft offers to import it. The window also opens with `⇧⌘I`, on any folder.

1. Photos are grouped by day. Those already imported are greyed out and unticked. Tick by photo, by day, by type, or all of them; Shift + click ticks a range.
2. Choose “Copy to a folder” (a card) or “Index in place” (a disk that keeps its photos, nothing is copied).
3. For a copy, choose the destination and, if you like, subfolders such as `{year}/{year}-{month}-{day}`.
4. “Rename the copies” is unticked every time the window opens. Once ticked, a template such as `{date}_{project}_{counter}` applies, and the preview shows the real names.
5. Click “Import”: you can start culling from the first thumbnail.

Good to know:

- Every copy is read back from the disk and compared with the original. An interrupted import leaves no incomplete photo; run it again and what is already copied is recognized.
- If a name is taken, a number is added. Nothing is replaced.
- The XMP file and the JPEG with the same name follow their RAW and take the same name.
- **Videos are not imported**: copy them before formatting the card.
- The destination folder joins the library, along with the photos it already contains.
- “Recent imports”, on the left, keeps the imports of the last 30 days. The full history is in “File › Import history…”.
- For each disk: always offer, index in place or ignore (right-click its name). Window, banner or nothing at all: “Preferences › Import”.

## Sorting by rules

“File › Sort by rules…” (`⇧⌘R`) sorts the selection, a folder, a collection or the whole library. Right-clicking a folder or a collection opens the same window.

1. Write your rules on the left. A rule has conditions (camera, lens, date, ISO, rating, keyword…) and one action: move, copy, add to a collection, add a keyword or set a color.
2. The destination folder accepts variables: `Photos/{year}/{camera}`, `Clients/{keyword:Client}`. The latter takes what follows `Client|` in the photo's keywords.
3. On the right, the table shows where each photo would go. **Nothing has moved yet.** Conflicts, photos waiting for a disk and photos no rule takes are in separate tabs.
4. Click “Apply”, then confirm.

Good to know:

- Rules apply in order. Either the first match wins, or they all apply; a photo is then moved only once.
- A RAW, its JPEG and their XMP files always go together, based on the RAW. Ratings and collections follow.
- If a name is taken, a number is added or the photo stays where it is: your choice.
- To another disk, each copy is read back and compared, then the original goes to the Trash. An unplugged disk puts the rule on hold.
- A photo without a capture date uses the file date; the table says so.
- `⌘Z` undoes the last sort. “File › Operations log…” also undoes older ones, even after quitting the app or a crash.
- To sort after each import: “After the import”, in the import window. The simulation opens at the end and waits for your approval.
- To move photos without a rule: `⇧⌘M`.
- Rules are readable TOML files, in `~/Library/Application Support/ShelfCraft/regles`. The `…` menu imports and exports them.

## Renaming, rotating and annotating in batches

Select photos, then:

- **Rename** (`F2`): a template such as `{date}_{project}_{counter}`, the same as for imports. The table shows every new name. A RAW, its JPEG and their XMP take the same name.
- **Rotate in files** (“Photo › Rotate in files…”): fixes the orientation of a whole series, for every app. Only the orientation tag of JPEG, TIFF and DNG files changes. A RAW is never modified: its rotation goes to its `.xmp`, as for a HEIC or a PNG.
- **Write ratings into photos** (“Photo › Write ratings into photos…”): stars, colors and keywords inside JPEG, HEIC and DNG files. No type is ticked at first.

For each modified file, the new version is written next to it, read back, and its image compared with the original; only then does it take its place. Dates and Finder tags are kept. Undoing gives back the previous file, byte for byte.

`⌘[` and `⌘]` still only write to the `.xmp`. “Write the current rotation” carries it into the files.

## Removing duplicates

“File › Find duplicates…” (`⇧⌘D`) gathers photos into groups:

- **Identical**: same content, whatever the name and folder.
- **Similar**: the same photo, resized or recompressed. A slider sets the similarity. These groups are not ticked by default: check them.

The outlined photo is the one the app suggests keeping: the RAW, the largest, the one with ratings. Click another to keep it as well. Move the others to the Trash, or only mark them as rejected.

Good to know:

- The photo kept is read again just before. If it is missing, or if two copies are no longer identical, nothing is trashed.
- A RAW and its JPEG of the same name are not duplicates. Neither is a burst: the capture times differ.
- Copies on an unplugged disk are shown but cannot be removed.
- The search runs in the background and resumes if you quit the app.
- A cropped, rotated or heavily edited export is not recognized.
- `⌘Z` takes photos out of the Trash, as long as it has not been emptied. If macOS refuses, the app tells you how to put them back from the Finder.

## Framing photos

“File › Frames” (`⇧⌘F`) shows the photo in its frame. What you see is what will be written.

1. Pick a template: Polaroid, white or black band, even margin, text on photo, minimal.
2. On the right, adjust the margins, background, corners, shadow and text. Sizes are a percentage of the photo's short side, so the frame keeps its proportions at every size.
3. In a text, variables take the photo's values: `{camera} · {focal} · f/{aperture} · {shutter} · ISO {iso}`. If one is missing, it goes away with its separator; if all are missing, the whole line goes.
4. Choose the size (Instagram, stories, web…), the format and the folder.
5. Select one or more photos, then “Export” (`⇧⌘E`).

Good to know:

- **Nothing is ever replaced**: an export creates new files, with a number added if the name is taken.
- The GPS position is not copied unless you ask for it.
- “DC-S5M2” can show as “Lumix S5 II”: give each camera a name in “Logos and cameras…”.
- ShelfCraft comes with no logo. Import your own as SVG or PNG, and say which brands or cameras they are for.
- `{place}` comes from the photo's `Place|…` keyword, or from what you type.
- A RAW is framed from its embedded preview; the app warns you when it is small. Framing the export from Lightroom or LightCraft works better.
- If that export has lost its information, the app offers to use that of the RAW with the same name.
- “Save the preset” keeps every setting. Presets are TOML files, in `~/Library/Application Support/ShelfCraft/cadres`.

## Backups and crashes

Once a day, when it opens, ShelfCraft checks its catalog and keeps a copy of it. The last 7 are kept; you can change that number.

“File › Catalog and backups…” lets you check, back up right away, and go back to a copy. The catalog that was replaced stays in the list. If the catalog no longer opens, the app offers its backups at launch.

Good to know:

- **The catalog does not contain your photos**: they stay in your folders. Back them up as usual.
- If the app or the Mac stops suddenly, the next launch puts everything right: a photo is never half copied, an XMP never half written.
- An interrupted import keeps what was copied, and the app offers to resume the rest.
- An interrupted move, renaming or rewrite can be undone from “File › Operations log…”.
- Thumbnails deleted by macOS are rebuilt in the background, without getting in the way.
- Photos you have opened large from an external disk stay visible at 2,048 pixels when it is unplugged.

## With Lightroom, LightCraft and others

Ratings go to an `.xmp` file with the same name as the photo, using Lightroom Classic's fields (`xmp:Rating`, `xmp:Label`, `tiff:Orientation`, `dc:subject`, `lr:hierarchicalSubject`). Existing XMP files are read, and what ShelfCraft does not handle, such as develop settings, is left untouched.

Good to know:

- **Lightroom Classic only reads `.xmp` files for RAW photos** (RW2, CR2, CR3). For a JPEG, HEIC or DNG it only reads the metadata stored *inside* the file. To let it see your ratings, use “Photo › Write ratings into photos…”.
- If Lightroom already knows the photo, ask it to read the XMP again: “Metadata › Read Metadata from File”.
- A rejected photo is rated `-1`, as Lightroom does. “Picked” has no common field: LightCraft reads it, Lightroom does not.
- LightCraft ignores the rotation written in an XMP. “Rotate in files…” shows it the rotation for JPEG, TIFF and DNG files.
- French Lightroom expects “Rouge”, “Jaune”…: choose this in “Preferences › Metadata (XMP)”.
- Lightroom does not follow a photo moved or renamed by another app: it reports it missing, and you have to show it the new folder.
- When a RAW and a JPEG share a name, `IMG_1.xmp` belongs to the RAW and `IMG_1.JPG.xmp` to the JPEG.

## Install

You need a Mac with Apple Silicon (M1 or later) and macOS 11 or later.

1. Download `ShelfCraft-<version>.dmg` from the **[latest release](https://github.com/mael-lczz/ShelfCraft/releases/latest)** and open it.
2. Drag **ShelfCraft** onto the **Applications** folder next to it.
3. Open **ShelfCraft** from Applications.

The app is not notarized by Apple, so macOS refuses to open it the first time. To allow it:

1. Close the macOS message.
2. Open “System Settings › Privacy & Security” and scroll down to “Security”.
3. Next to “ShelfCraft was blocked”, click “Open Anyway”, then confirm.

This is needed once per version. The `.zip` holds the same app, without the disk image.

**Updating.** Once a day, ShelfCraft asks GitHub whether a new version exists and announces it at the bottom of the window. Nothing downloads or installs by itself: quit ShelfCraft, then replace the app in Applications. The catalog and settings are kept. To turn this check off: “Preferences › General”.

The first time it reads certain folders or an external disk, macOS asks for permission: accept it.

## Build it yourself

Type the commands one by one in the Terminal app.

1. Install Apple's tools if you don't have them:

   ```bash
   xcode-select --install
   ```

2. Install Rust 1.95 or later from [rustup.rs](https://rustup.rs).
3. Get the code:

   ```bash
   git clone https://github.com/mael-lczz/ShelfCraft.git
   ```

4. Enter its folder:

   ```bash
   cd ShelfCraft
   ```

5. Build the app:

   ```bash
   cargo xtask bundle
   ```

6. Open the `dist` folder, drag **ShelfCraft** to **Applications**, then double-click it.

To run it without building the bundle: `cargo run --release`. `packaging/macos/release.sh` makes the `.dmg` and `.zip` published in releases; `SHELFCRAFT_DIST=<folder>` writes them somewhere other than `dist`.

## Connect Claude (MCP)

ShelfCraft contains an MCP server: Claude can search your photos, see them in low resolution, cull and organize them in the open app, as you watch.

### The easy way

1. Drag ShelfCraft to **Applications** and open it: agents remember where the app is.
2. In the app: “Preferences…” (`⌘,`) › “AI agents (MCP)”. Installed agents are listed.
3. Connect Claude Desktop or Claude Code.
4. Quit Claude completely (`⌘Q`) and open it again.
5. Ask, for example: “Find my November photos in ShelfCraft and give 4 stars to the sharpest ones”.

### By hand, Claude Desktop

1. In Claude's settings, “Developer” page, click “Edit Config”. Open the file `claude_desktop_config.json` with TextEdit.
2. Add ShelfCraft. If the file already has `mcpServers`, add only the `"shelfcraft"` part.

   ```json
   {
     "mcpServers": {
       "shelfcraft": {
         "command": "/Applications/ShelfCraft.app/Contents/MacOS/ShelfCraft",
         "args": ["mcp"]
       }
     }
   }
   ```

3. Save, quit Claude (`⌘Q`) and open it again.

### By hand, Claude Code

```bash
claude mcp add --scope user shelfcraft -- /Applications/ShelfCraft.app/Contents/MacOS/ShelfCraft mcp
```

Then `/mcp` in Claude Code should list `shelfcraft`.

### What the agent can do

You choose how far agents can go in “Preferences › AI agents (MCP)”:

| Level | What it allows |
|---|---|
| Read only | search, see, simulate |
| Non-destructive | also rate, cull and organize into collections; nothing in the photo files |
| Everything | also import, move, rename, rewrite, frame and move to the Trash |

The ✋ sign marks what waits for your approval in the app, every time. The window shows what will change, and the Enter key is not enough to accept. The “Trust for this session” box skips the next questions, for that agent and until ShelfCraft is closed.

In parentheses, a tool's level when it differs from its group's.

**Search and see** (level: read only)

| Tool | Purpose | Example request |
|---|---|---|
| `get_library` | disks, folders, cameras, lenses, keywords | “What is in my library?” |
| `get_statistics` | photos by camera, year, month, rating… | “How many photos a year with the Lumix?” |
| `search_photos` | search and filter, with the filter bar's criteria | “Find November's 4-star photos.” |
| `get_photos` | all metadata of a photo | “What shutter speed was this one?” |
| `contact_sheet` | up to 30 thumbnails in one image | “Spot the series in this folder.” |
| `view_photos` | see photos in low resolution, up to 1,600 pixels | “Which of these three is the sharpest?” |
| `get_selection` | what you are looking at and have selected | “What do you think of these photos?” |

**Show and cull** (level: non-destructive)

| Tool | Purpose | Example request |
|---|---|---|
| `show_photos` | show photos in the app | “Show me the sharpest ones.” |
| `mark_photos` | rating, flag, color, keywords, rotation | Give them 4 stars and “Place\|Paris”. |
| `save_metadata` | write pending XMP files | “Save the metadata.” |
| `stack_photos` | stack, unstack, expand, collapse, choose the cover | “Stack this burst.” |
| `set_preferences` | language, theme, sorting, display | “Switch to the light theme.” |

**Collections** (level: non-destructive)

| Tool | Purpose | Example request |
|---|---|---|
| `list_collections` | collections, and the criteria of smart ones (read) | “Which collections do I have?” |
| `edit_collection` | create or change an album, a set, a smart collection | “Create a collection of 2026's 5-star photos.” |
| `fill_collection` | add photos to an album, or remove them | Add them to “Portfolio”. |
| `delete_collection` | delete a collection ✋ | Delete “Tests”. |

**Folders and disks** (level: non-destructive)

| Tool | Purpose | Example request |
|---|---|---|
| `add_folder` | follow a folder ✋ | “Add my Photos folder.” |
| `remove_folder` | stop following a folder ✋ | Remove “Archives”. |
| `relocate_folder` | tell where a folder was moved ✋ | “I moved Vosges to the SSD.” |
| `refresh_folders` | read the folders again | “Refresh the folders.” |
| `forget_missing` | forget photos whose file is gone ✋ | “Forget the missing photos.” |
| `list_volumes` | cards and disks plugged in (read) | “Which card is plugged in?” |
| `eject_volume` | eject a card or disk ✋ (files) | “Eject the card.” |

**Import** (level: everything)

| Tool | Purpose | Example request |
|---|---|---|
| `read_volume` | content of a card or folder (read) | “How many new photos on the card?” |
| `import_photos` | import ✋ | “Import yesterday's into Photos/2026.” |
| `import_status` | answer, progress and history (read) | “Is the import done?” |

**File, rename, rewrite** (level: everything)

| Tool | Purpose | Example request |
|---|---|---|
| `list_rule_sets` | saved rule sets (read) | “Show my rules.” |
| `save_rule_set` | create or change a rule set (non-destructive) | “Write a rule by year and camera.” |
| `delete_rule_set` | delete a rule set ✋ (non-destructive) | Delete the “Test” rules. |
| `simulate_rules` | simulate filing by rules (read) | “Where would this import's photos go?” |
| `simulate_move` | simulate a photo-by-photo move (read) | “Separate portraits and landscapes.” |
| `simulate_rename` | simulate a renaming (read) | “Rename to {date}_{counter}.” |
| `read_simulation` | read a simulation, page by page (read) | “Show the conflicts.” |
| `apply_simulation` | apply a move or a renaming ✋ | “Go ahead, apply it.” |
| `rotate_files` | fix the orientation in the files ✋ | “Straighten these photos.” |
| `write_notes_to_files` | write ratings into the photos ✋ | “Write my stars into the JPEGs.” |
| `find_duplicates` | search for duplicates and read the groups (read) | “Do I have duplicates?” |
| `resolve_duplicates` | move to the Trash ✋, or mark as rejected (non-destructive) | “Keep the RAW, trash the copies.” |
| `list_operations` | answer, progress and log (read) | “What was moved yesterday?” |
| `undo_operation` | undo a file operation ✋ | “Put everything back.” |

**Frames** (level: everything)

| Tool | Purpose | Example request |
|---|---|---|
| `list_frame_presets` | templates and presets (read) | “Which frames do I have?” |
| `preview_frame` | see a framed photo (read) | “Show it as a polaroid.” |
| `save_frame_preset` | create or replace a preset (non-destructive) | Save this frame as “Site”. |
| `delete_frame_preset` | delete a preset ✋ (non-destructive) | Delete the “Test” frame. |
| `make_frames` | export framed images ✋ | “Frame my 5-star photos for Instagram.” |
| `frames_status` | answer, progress and files created (read) | “Is the export done?” |

**Follow-up** (level: non-destructive)

| Tool | Purpose | Example request |
|---|---|---|
| `get_preferences` | preferences and agent permissions (read) | “What are you allowed to do?” |
| `catalog_status` | catalog status and backups (read) | “Is my catalog backed up?” |
| `back_up_catalog` | check and back up the catalog | “Make a backup before you start.” |
| `list_activity` | what agents have done (read) | “What did you change today?” |
| `undo_action` | undo one specific action, even an older one | “Undo only the keywords.” |
| `stop_action` | stop what is running | “Stop the duplicate search.” |
| `undo` | undo the last change, if an agent made it | “Undo.” |
**Resources**: the agent can also read `shelfcraft://library`, `statistics`, `collections`, `rules`, `frames` and `activity`.

**Ready-made requests** (MCP prompts): “Sort a card”, “Prepare a selection for a client”, “Frame the 5-star photos”. In Claude Code, type `/mcp__shelfcraft__` to see them.

**Limits**: 500 photos per search page, 30 thumbnails per contact sheet, 12 previews per call (4 above 1,024 pixels).

### Follow and undo

The “Agent activity” panel (“View › Panels” menu) shows every action: the time, the agent, the photos, your answer. Click one to see its photos. The arrow undoes an action, even if others came after it; “Undo all” undoes a whole session. What you have changed since is kept.

Good to know:

- Seeing photos is listed too: those previews go to the agent's AI service.
- The panel keeps the last 2,000 actions. Once the app has been restarted, only file operations can still be undone.
- Imported photos and framed images stay: they are new files.
- Through these tools, an agent can neither change its own permissions nor trust itself.

The channel between the agent and the app is local (`127.0.0.1`) and protected by a token. `ShelfCraft mcp --headless` runs the tools without opening the app, except those that need your approval.

## Privacy

Your photos and their metadata never leave your computer. The only Internet access is a check for a new version on GitHub, once a day: it sends nothing about you or your photos (GitHub sees your IP address, like any website) and can be turned off in “Preferences › General”. A connected agent, however, may pass the previews and metadata it requests on to its AI service, GPS position included.

## Test and measure

```bash
cargo test --workspace
```

```bash
cargo clippy --workspace --all-targets
```

```bash
cargo xtask bench path/to/a/folder
```

The bench reads the folder and writes nothing to it; its catalog is temporary. Measured on a 14" MacBook Pro M5 Pro, 1,000 RW2 files on the internal disk, already in the file cache:

| Measure | Result | Target |
|---|---|---|
| First thumbnail | 0.02 s | < 1 s |
| 1,000 RAW files indexed with thumbnails | 1.1 s | < 20 s |
| Loupe, 1,920 px image | 6 ms | < 50 ms |
| Loupe, Retina screen, no preloading | 54 ms | < 50 ms |
| Frame, preview at each adjustment | 18 ms | |
| Frame exported at 2,048 px | 49 ms per photo | |
| Peak memory | 216 MB | |

In normal use, neighboring photos are prepared in advance.

With 100,000 real photos (RAW, JPEG, HEIC):

| Measure | Result | Target |
|---|---|---|
| Opening the app | 0.3 s | < 1 s |
| Scrolling, computing per frame | 0.5 ms, 2.1 ms at worst | < 8.3 ms (120 Hz) |
| Filtering, sorting, changing folder | 3.3 ms at worst | < 8.3 ms |
| Rating 100,000 photos at once | one 23 ms frame | < 8.3 ms |
| Memory in the grid, then in loupe | 0.65 GB, then 2.2 GB | |

Scrolling at full speed can still drop a frame now and then (15 to 19 ms). To repeat these measurements, `cargo xtask library <photos> <folder> 100000` builds the library. On an APFS disk it only takes a few gigabytes.

## Code

| Folder | Role |
|---|---|
| `crates/core` | Model, filters, sorting, name templates, rules, settings, translations |
| `crates/media` | Format reading, EXIF, previews, color, XMP |
| `crates/catalog` | SQLite database and migrations |
| `crates/frames` | Frame rendering: text, logos, encoding |
| `crates/engine` | Indexing, importing, sorting, frames, watching, cache, history, XMP writing |
| `crates/platform-macos` | Disks, Trash and HEIC (Apple APIs) |
| `crates/mcp` | MCP server, channel with the app, agent connection |
| `crates/ui` | egui interface and end-to-end tests |
| `apps/shelfcraft` | Launcher |
| `xtask` | Icons, macOS bundle, bench |

Technical choices are explained in [DECISIONS.md](DECISIONS.md), versions in [CHANGELOG.md](CHANGELOG.md) (both in French).

## License

ShelfCraft is released under the [PolyForm Noncommercial 1.0.0](LICENSE) license. You may use, study, modify and share it for **noncommercial** purposes. Any commercial use requires permission.

Third-party fonts, icons and code keep their own licenses: see [NOTICE.md](NOTICE.md).

© 2026 mael_lczz
