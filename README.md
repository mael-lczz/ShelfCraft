# ShelfCraft

**Sort your photos fast, where they are, offline and without an account.**

ShelfCraft is a native photo library app written mostly in Rust (egui), for macOS on Apple Silicon. It indexes photos in their own folders, never locks them into a library of its own, and lets you cull, rate and tag them from the keyboard. Ratings, labels and keywords go to XMP files next to the photos, so that other apps can read them.

*[Lire en français](README.fr.md)*

Version 0.6.0. Independent project, following the conventions of the ArtCraft suite, not affiliated with ArtCraft.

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
| Catalog and settings | `~/Library/Application Support/ShelfCraft` |
| Thumbnails (rebuilt if deleted) | `~/Library/Caches/ShelfCraft` |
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

| Key | Action |
|---|---|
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

1. Download `ShelfCraft-<version>.zip` from the **[latest release](https://github.com/mael-lczz/ShelfCraft/releases/latest)** and open it.
2. Drag **ShelfCraft** to **Applications**, then double-click it.
3. The app is not notarized by Apple. If macOS blocks it, allow it in “System Settings › Privacy & Security” (“Open Anyway”).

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

To run it without building the bundle: `cargo run --release`. `packaging/macos/release.sh` makes the zip published in releases.

## Connect Claude (MCP)

ShelfCraft contains an MCP server: Claude can search your photos, see them in low resolution and rate them in the open app, as you watch.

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

| Tool | Purpose |
|---|---|
| `get_library` | disks, folders, cameras, lenses, keywords |
| `search_photos` | search and filter, with the filter bar's criteria |
| `get_photos` | all metadata of a photo |
| `view_photos` | see photos in low resolution |
| `mark_photos` | rating, flag, color, keywords, rotation |
| `list_collections` | collections, and the criteria of smart ones |
| `edit_collection` | create or change an album, a set, a smart collection |
| `fill_collection` | add photos to an album, or remove them |
| `delete_collection` | suggest a deletion, which you accept or decline in the app |
| `stack_photos` | stack, unstack, expand, collapse, choose the cover |
| `save_metadata` | write pending XMP files |
| `list_volumes` | cards and disks plugged in |
| `read_volume` | content of a card or folder, before importing |
| `import_photos` | offer an import, which you accept or decline in the app |
| `import_status` | answer, progress and import history |
| `list_rule_sets` | saved rule sets |
| `save_rule_set` | create or change a rule set |
| `simulate_rules` | simulate sorting by rules |
| `simulate_move` | simulate a sort chosen photo by photo |
| `read_simulation` | read a simulation, page by page |
| `apply_simulation` | suggest applying it, which you accept or decline in the app |
| `list_operations` | answer, progress and operations log |
| `simulate_rename` | simulate a batch renaming |
| `rotate_files` | suggest fixing the orientation of photos |
| `find_duplicates` | search for duplicates and read the groups |
| `resolve_duplicates` | suggest the Trash, or mark as rejected |
| `undo_operation` | suggest undoing an operation |
| `list_frame_presets` | frame templates and presets |
| `preview_frame` | see a framed photo, without writing anything |
| `save_frame_preset` | create or replace a frame preset |
| `make_frames` | suggest a frame export, which you accept or decline in the app |
| `frames_status` | answer, progress and files created |
| `undo` | undo the last change, if an agent made it |

An agent cannot move, rename, modify or trash a photo without your approval in the app; imports and frames ask for it too. The channel between the agent and the app is local (`127.0.0.1`) and protected by a token. `ShelfCraft mcp --headless` runs the tools without opening the app, except those that need your approval.

## Privacy

ShelfCraft never contacts the Internet. A connected agent, however, may pass the previews and metadata it requests on to its AI service, GPS position included.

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
| 1,000 RAW files indexed with thumbnails | 1.0 s | < 20 s |
| Loupe, 1,920 px image | 7 ms | < 50 ms |
| Loupe, Retina screen, no preloading | 54 ms | < 50 ms |
| Frame, preview at each adjustment | 17 ms | |
| Frame exported at 2,048 px | 51 ms per photo | |
| Peak memory | 211 MB | |

In normal use, neighboring photos are prepared in advance.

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
