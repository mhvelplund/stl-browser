# Features: how they work

How each feature behaves today, the rules behind it, and where it lives. Read [`index.md`](index.md) first for the
crate map and the data on disk. [`ui.md`](ui.md) covers the UI side, and [`known-issues.md`](known-issues.md) lists
open problems.

## Indexing

### Roots, volumes and collections

- **Add folder** registers a *root*, which becomes a top-level *volume*. Each top-level subfolder of the root is a
  *collection*: `collection = "<volume>/<top folder>"`, or just `<volume>` for files directly in the root.
  `coll_path` is the source's path relative to its collection folder.
- **The volume name** is the root folder's last path component. A drive root (`D:\`) gives `D:` (`names::volume_name`).
- **Overlapping roots:** a root inside another root is never scanned on its own (`covering_root`), so each source is
  stored once, under the outermost root. The inner root still shows up as its own volume, which aliases the content of
  its folder in the outer volume (see [`virtual-tree.md`](virtual-tree.md)).
- **Adding the same folder twice**, with a different case or a trailing `\`, returns the existing root.

### Discovery (`stl-scan::discover`)

- Walks the root in sorted order. It skips dot-folders (such as another tool's `.3d-model-library\`), junk files
  (`desktop.ini`…) and secondary RAR volumes (`.partN.rar` with N ≠ 1). `archive_stem` strips `.part01`.
- Emits one source per archive, plus one *folder source* per top-level folder that holds loose (non-archive, non-junk)
  files. Unreadable folders are skipped with a warning.

### Listing (`stl-scan::archive`, `nested`)

- ZIP, 7Z and RAR are read natively (`zip`, `sevenz-rust2`, `unrar`) behind one `Archive` trait. No 7-Zip is needed.
- **Entry format:**
  - `path` is `/`-separated, with nested archives as path segments (`a/b.zip/c.stl`).
  - `chain` lists the raw member names to open in order, outermost first.
  - `crc` is 8 uppercase hex characters, or `""` when the format gives none.
  - Backslash member names (zips made on Windows) are normalised to `/` in `path` and kept raw in `chain`, so
    extraction still finds them.
- **Nesting:** archives are opened up to 3 levels deep. A nested archive stays in the listing as its own entry, with its
  children below it. Nested archives up to 256 MiB are read in memory. Bigger ones, and every archive nested in a RAR,
  are spilled to a temp file. unrar can't read a temp file that is still open, so close the handle first
  (`NamedTempFile::into_temp_path`).
- **Failures:** if the outer archive fails, the source gets `error` and the scan continues. A nested archive that fails
  becomes a warning. A panic inside an archive library is caught (the release profile uses `panic = "unwind"`) and
  recorded the same way.
- **Password-protected archives** are detected from their headers. Nothing is ever decrypted and no format may prompt
  for a password:
  - ZIP: the encryption flag in the central directory.
  - 7Z: a password-required error on open, or an AES coder in a block.
  - RAR: encrypted headers, or an encrypted entry.

  Such an archive is stored with `locked = 1` and no entries, and it isn't retried until its size or mtime changes. A
  locked nested archive is an entry with `locked = 1`. Both show as padlock items.

### Rescans (`stl-index::scanstore`, `resolvestore`)

- **Incremental, per source:** a source with the same size, mtime and (for folder sources) file-name fingerprint keeps
  its cached listing. Anything else is re-listed, with its entries replaced in one transaction. Vanished sources are
  deleted, and a source that failed last time is always retried.
- **A missing root folder** is reported (`status` flags it `missing`) and its data is left alone, so it stays
  browsable.
- **Resolving:** after the scan, every collection with a source listed or removed is resolved again (`dirty`), plus
  any collection that was never resolved. Resolved rows of collections with no sources left are dropped. The
  resolution unit is (root, collection). See [`archive-patterns.md`](archive-patterns.md).
- **Scope:** "Rescan folder" (the toolbar button inside a folder, or right-click → Rescan on a folder tile) rescans only
  that folder. `browse::scope` takes the node's real paths, cuts each at the first `!` (a member means "that archive"),
  keeps disk paths only and drops covered ones. Discovery still walks the whole root, but only sources in scope are
  listed or deleted. A source is in scope when its path is under a scope path, or when it is a folder source whose
  folder contains the scope (except the root's own folder source). At Library everything is rescanned.
- **Stop:** the cancel flag is checked before each source. A stopped run deletes no vanished sources, because it
  hasn't seen them all. It still resolves the collections it changed, so the DB stays consistent, then skips the
  remaining roots. Listing a single big archive can't be interrupted part-way.
- **Index runs in the app** (`indexer.rs`) run on a background thread with their own SQLite connection (WAL), so
  browsing keeps working. Only one run at a time: `try_begin_index` hands out a guard that clears the busy flag on drop,
  and a second request is refused. Events: `index-progress { index, total, name }` per source, and exactly one
  `index-done` (stats, `cancelled`, warnings or error). A panic in a run is caught and reported. The worker rebuilds
  the Files tree (and the generated tags) and swaps it in before it sends `index-done`.

## The Files view

The app has one view, the Files view: the real disk and archive layout, where archives open like folders. It opens on
Library. The tree is built in memory from the DB (`views.rs` loads rows, `stl-core::vtree` builds it) and cached in
`AppState` with per-node counts. The index worker rebuilds it after every run. The resolver's model tree is built
alongside, only to copy its generated tags onto the Files nodes (see [Generated tags](#generated-tags-vtreetagsrs-vtreemodelsrs-viewsrs)),
and then dropped. Layout and naming rules are in [`virtual-tree.md`](virtual-tree.md).
`stlx tree [<path>] [--depth N] [--real]` prints the Files tree.

- **`list_folder(path)`** takes the path as name segments (a name may contain `/`) and lists the deepest folder
  that still exists. A path that ends on a file lists that file's folder. The returned `path` says where it ended up,
  so the UI follows when a folder vanished in a rescan.
- **Counts** (`vtree::counts`): `files` counts `model`/`scene` files, `images` counts images. Inner-root volumes share nodes, so the tree is a DAG: walks are iterative and memoised. Folder counts are not
  filtered by `shown_extensions`.
- **Shown file endings** (`stl_core::vtree::filter::Shown`): only the endings in `~/.stl-browser/config.yaml`
  (`shown_extensions`) show, in listings, in search and in exports. Folders, archives and locked archives always
  show, and so does an inner archive that wasn't expanded (a file node named `x.zip`). Defaults when the key is
  missing: `stl obj 3mf fbx blend dae`, `lys lyt chitubox ctb photon sl1`, `jpg jpeg png gif webp bmp`,
  `pdf txt md html htm`. The file is read once at startup. A missing file is written as a commented template, and one
  that doesn't parse is ignored (defaults apply, and the status bar says why). `browse::visible` applies the filter.
  `mtl` is hidden by default, so an exported OBJ loses its materials unless `mtl` is added. Folders that hold only
  hidden files still show, as empty folders.

## Thumbnails and the carousel

### Cache (`stl-thumb`, `thumbstore.rs`)

- Files: `~/.stl-browser/thumbs/<location>/<content>.jpg`, within 256×256 (`THUMB_SIZE`), JPEG quality 80. Images keep
  their shape. Mesh renders are square on the tile grey `#2A2E34`, because JPEG has no transparency. Small images are
  scaled up.
  - `<location>` = the first 16 hex chars of blake3(source path + `\0` + chain).
  - `<content>` = `<crc>-<size>` for archive entries with a stored CRC, else blake3 of the bytes (loose files).
- **The CRC shortcut:** an archive entry's cache name is known without extracting it, so a cache hit costs nothing.
- **`thumbs` rows** (`entry_id`, `cache_rel`, `status`, `error`) cascade with their entry. An `ok` row counts only while
  its file exists, so deleting `thumbs/` regenerates everything. An `error` row isn't retried until the entry changes.
- **What gets a thumbnail:** images `jpg jpeg png webp gif bmp` (≤ 64 MiB), meshes `stl obj` (≤ 256 MiB) and scenes
  `3mf lys` (≤ 512 MiB). Bigger files get an error row ("too large") without being read. macOS AppleDouble files
  (`__MACOSX/`, `._x.stl`) get none.
- **More files next to the still** (`cache.rs`). An entry counts as cached (`is_complete`) only when they are all there.
  A still cached without them is answered at once *and* queued, and the job fills in the rest without touching it:
  - a mesh's turntable strip `<content>.spin.jpg`;
  - a 3MF's carousel pictures `<content>.p<i>.jpg`, then their count `<content>.pics` (written last, also when it is 0).
- **The renderer** (`raster.rs`) is a CPU z-buffer, so no GPU is needed. It uses an orthographic isometric camera from
  (1, −1, 1) with Z up, fitted to the projected bounds with a 6 % margin. Shading is flat, two-sided grey Lambert, with
  the light 25° up-left of the view direction. It renders at 2× and box-downsamples. Flat, point and empty meshes must
  not panic. `cargo run --release -p stl-thumb --example thumb -- [--spin|--all] <in> <out.jpg>` writes one file's
  still, its strip, or a 3MF's whole carousel.
- **The turntable strip** is `SPIN_FRAMES` (12) squares side by side (3072×256): the camera steps 30° around Z from the
  still's view, every frame with one scale and centre (the bounding box's middle), so the model turns in place. It is
  made in the same pass as the still while the triangles are in memory, because making it on hover would mean
  extracting the file again (seconds in a big solid RAR). Frames skip the 2× supersampling, yet the strip still costs
  about 8× the still (~2.5 s for a 240 MB STL). A JPEG strip rather than a GIF: same encoder and naming, no 256-colour
  banding. A strip that fails leaves the still alone.
- **Scene previews** (`preview.rs`) are the pictures the files carry, not renders:
  - **LYS** is an Electron asar container: `u32 4`, `u32` header pickle size, `u32`, `u32` JSON length, the JSON file
    table at offset 16 (`mangoFiles`, or `files`), data from 8 + pickle size. The thumbnail is its `preview.png`
    (512×512 in the real data; `offset` is a decimal string).
  - **3MF** is a ZIP. The default picture is the package thumbnail its `_rels/.rels` names (OPC type
    `…/metadata/thumbnail`), else `Metadata/thumbnail.png`, else `Metadata/plate_1.png`. Its carousel then has the
    plate renders `Metadata/plate_<n>.png` by plate number and the designer's photos `Auxiliaries/Model Pictures/*` by
    name, never the default again, at most 12 (`MAX_EXTRAS`); one that won't decode is skipped. Small copies
    (`plate_N_small`, `thumbnail_*`), unlit renders, top views, the slicer's object-picking masks (`pick_N`) and profile
    pictures are left out. A 3MF without any picture has no thumbnail; rendering its mesh XML is not built.
  - Broken or cut-off files are an error, never a panic.

### Queue and service (`queue.rs`, `app/src-tauri/src/thumbs.rs`)

- **`request_thumbs(high, low)`** does one lookup. It returns the ids already ready (with urls) and the failed ones
  (`url: null`), and replaces the queue with the rest. It **replaces rather than appends**, so a folder you left doesn't
  keep the workers busy. An id in both lists counts as high, and in-flight ids are not queued again.
- **Workers** are std threads (cores − 1). rayon doesn't fit, because the queue needs priorities, grouping and
  replace. A worker takes the first high job (else low), then every queued job from the same archive level, up to 64.
  It reads them in one archive pass (`extract_many_entries`) and renders. A panic in a batch is caught. Each job emits
  `thumb-ready { entryId, url | null, extras, pending }`; `extras` are the urls of a file's own carousel pictures (a
  3MF's), also in `request_thumbs` answers.
- **The `thumb` protocol** serves `http://thumb.localhost/<rel>` on Windows and `thumb://localhost/<rel>` on macOS
  (`thumbs.rs` `thumb_url`). `rel` must pass `cache::is_valid_rel`
  (16 lowercase hex, `/`, `[0-9a-f-]+` with an optional `.spin` or `.p<n>`, `.jpg`), otherwise the answer is 404, and
  so is a missing file. Responses are `image/jpeg` and cached as immutable, because names are content hashes.
- The UI asks for what is on screen (high) and the rest of the folder (low), debounced 120 ms. Entry ids stay valid
  until an index run, so the url and extras maps are cleared on `index-done`.
- **Turning on hover:** a tile showing a mesh still loads its strip after the pointer rests 250 ms and slides it by
  whole frames (CSS `steps(12)`, 1.2 s a turn). A strip that isn't there yet, or fails, leaves the still. Off under
  `prefers-reduced-motion`.

### Carousel slots (`browse.rs`)

Each `Item` carries `composite` (0–4 cells, empty = no composite slot), `pics` and `slot`. The UI's slot list is
`[composite?] ++ pics`.

- **A leaf** with a thumbnail kind gets `pics = [itself]`. A file with pictures of its own (a 3MF) gets them as more
  slots in the UI once its thumbnail arrives (`carousel.ts`, `sub` slots): `[still, picture 1…n]`, never a composite,
  slot 0 (the `.rels` picture) by default. Choosing picture n saves `<file's entry key>#<n>`; `browse.rs` turns that
  back into `slot = n`, and the UI shows slot 0 until the pictures have arrived.
- **Scene previews count as meshes** when a folder collects pictures: they fill its carousel and composite only when it
  has no images.
- **A folder-like node** collects up to 11 images (`MAX_IMAGES`) and then up to 6 meshes (`MAX_MESHES`), depth-first in
  tree order, deduplicated by entry. A saved choice that is a deeper picture not among them is put first.
- **A folder's chosen picture stands in for that folder:** when the walk reaches a descendant folder with a saved
  choice that resolves to a picture below it, it takes just that picture and doesn't go in. A `composite` choice or a
  stale one doesn't stand in.
- **The composite** holds each folder-like child's shown picture (its chosen or default slot; the first pic if that is
  a composite), up to 4. It is filled up from the node's own images, and from its meshes only when it has no images. It
  needs at least 2 cells.
- **Default slot:** slot 0.
- **Saved choices** (`select_thumb(node_key, image_key)`, the `selected_thumb` table, keyed by `f:` node keys,
  with `image_key` = an entry key, `<entry key>#<n>` or `composite`) are honoured only while they still exist.
- Right-click → **Use as folder thumbnail** on an image or mesh tile saves it for the open folder (`Listing.key`).

## Drag-out and Extract to…

- **Export plan** (`stl-core::vtree::export`): the folders and files a drag writes, depth-first in tree order, each
  folder before its contents. Paths mirror the listings: lowercase names, the `_N` clash names, only shown files.
  Locked items and files without an entry are left out and counted as skipped.
- **Windows-safe names** (`safe_name`): `< > : " / \ | ? *` and control characters become `_`, trailing dots and spaces
  are dropped, empty becomes `_`, device names (`con`, `com1.stl`…) get a leading `_`, and names that clash after this
  get `_2`, `_3`.
- **Targets:** `begin_drag(targets)` and `extract_to(targets, dest)` take `Target { path, name }` (`name ==
  ""` = the folder at `path`), so search hits from many folders go together. `nodes_for` drops a target that lies
  inside another target, and clashing top-level names get the plan's postfix.
- **Hidden items** below the targets are left out unless Show hidden is on (`export_plan_hiding`; see
  [Hidden items](#hidden-items)). `begin_drag` and `extract_to` take `show_hidden`, and the files left out are counted
  in `ExportPlan.hidden`, `DragInfo.hidden` and `ExtractDone.hidden`.
- **Locate up front** (`stl-index::export`): every file's (source kind, source path, chain, size) is looked up when the
  plan is made, and entry ids are never trusted after that. Drags and Extract to… are refused during an index run,
  because a run re-lists sources and reuses entry ids.
- **Extraction** goes through one `ExtractSession` (`stl-scan::session`) per drag or extract. It keeps the stack of
  open nested archives, so files from the same archive in a row don't reopen it. A failed file drops the stack. 7z and
  RAR decode from the start for every member, so file-by-file extraction is quadratic: Extract to… writes a whole 7z/RAR
  level in one pass, and a drag reads the level on the first request into it, keeping the other files in delete-on-close
  temp files (up to 2 GiB). Zip members and loose files are read directly. A panic in a reader fails only that file.

### The drag (`stl-drag`)

- **Gesture:** pressing a tile and moving 6 px (`dragstart.ts` `THRESHOLD`) with the primary button held calls
  `begin_drag` with the selection, or with just that tile when it isn't selected. If the button is already up when
  the drag would start, no drag starts.
- **Descriptors** are one per folder and file of the export plan, with `/`-separated relative paths, served by the same
  `DragContents` (`FileServer` with the read-ahead) on both platforms.

#### Windows (OLE)

- If the button is up when `DoDragDrop` would start, no drag starts (`primary_button_down` honours swapped buttons).
- **The data object** offers `CFSTR_FILEDESCRIPTORW` (one descriptor per folder and file, converted to `\` separators,
  `FD_ATTRIBUTES | FD_PROGRESSUI`, plus `FD_FILESIZE` when known), `CFSTR_FILECONTENTS` (one `IStream` per file,
  extracted only when Explorer asks) and `CFSTR_PREFERREDDROPEFFECT` = copy. It implements `IDataObjectAsyncCapability`,
  so Explorer copies on its own thread with its own progress dialog.
- **Threads:** the object is created in the MTA (kept alive by `CoIncrementMTAUsage`, in `prepare`). `run_drag` runs
  `DoDragDrop` on the main STA thread (`run_on_main_thread`) with a marshaled proxy, so Explorer's calls go to COM
  worker threads and never block the UI.
- **Streams** are delete-on-close temp files, so nothing is held in memory or left behind after a crash.
- **Sizes:** Explorer copies exactly the declared size. A file without a size, or longer than its indexed size (a stale
  index), fails rather than being truncated.
- **Paths over 259 characters** don't fit in a descriptor. They are left out of a drag, and the UI says how many.
  Extract to… still writes them.
- `tests/drop.rs` drops on the shell's own drop target for a temp folder, so no mouse is needed.

#### macOS (file promises)

- **One `NSFilePromiseProvider` per top-level item** (a dragged file or folder), with a generic icon for its type as
  the drag image. A file's promise declares the type macOS knows for its extension (macOS 11+), else `public.data`; a
  folder's is `public.folder`. `run_drag` runs on the main thread from the window's content view with a synthesized mouse-dragged
  event; the drag goes on after it returns. Only copy is offered.
- **Finder asks for each item after the drop**, and the delegate writes it on its own serial `NSOperationQueue`, so
  the extraction never blocks the UI. The writing is `promise::Promises` (platform-neutral, unit-tested on both OSes):
  - Each file goes to a uniquely named `.<name>.….part` and is moved into place when complete; on failure nothing is
    left.
  - Nothing is overwritten: a name already in the drop folder becomes `name 2`, `name 2.stl`… as Finder does (a
    folder keeps its whole name, so `v1.2` becomes `v1.2 2`). The final move never replaces a file, so two drops into
    one folder at once can't clobber each other.
  - A folder writes all its files; a failed file doesn't stop the rest. The error handed back to Finder says how
    many files (and folders) could not be written, with the first error; whether Finder shows that text is up to
    Finder.
  - A panic in the delegate is caught and becomes that error, so it never unwinds into AppKit.
  - A file longer than its indexed size fails. There is no path length limit.
- **The read-ahead is released** when the drag is cancelled, after the last item is written, or, if Finder never
  asked for any of its files, when the next drag starts. A drag that is still being written is kept alive (its source
  and delegate) until its last item is done, even while later drags run.

### Extract to…

- Right-click → **Extract to…** picks a folder, then writes the plan on a background thread (`extract-progress
  { index, total, name }`, one `extract-done { ok, files, dirs, skipped, failed: [[rel, error]], dest, seconds,
  cancelled }`). With several items selected, this is the only menu entry ("Extract N items to").
- A top-level name that already exists becomes `name (2)`, `(3)`… (`unique_dest`), so nothing is overwritten. Files are
  written as `.part` and renamed when complete. A file that fails is reported and the rest are still written. It can be
  stopped. Only one extraction runs at a time.

## Opening files

- A double-click on a file (or right-click → Open) opens it in its default app (`open_file`, `tauri_plugin_opener`).
- A loose file opens in place. An archive member is written to `stl-browser-open/<n>/` in the OS temp folder first
  (`%TEMP%` on Windows, `$TMPDIR` on macOS; the folder is emptied at app start), and is marked as downloaded
  (`mark_downloaded`): a Mark-of-the-Web on Windows (`Zone.Identifier`, internet zone), the `com.apple.quarantine`
  xattr on macOS.
- Only models, scenes, images and documents (not `.html`/`.htm`) are opened, never programs, scripts or shortcuts from
  an archive (`export.rs` `openable`).
- Opening is refused during an index run. A second double-click while a file is still being extracted is ignored.

## Update check

The app looks for a newer release once per start (`app/src-tauri/src/update.rs`), so users of the plain exe or the
DMG learn about fixes without watching GitHub. It is the app's only network request, besides the installer download
that Update now starts.

- **When:** `UPDATE_CHECK_DELAY` (3 s) after the page mounts, in the background (`check_update`, an async command), so it
  never competes with the first listing. `check_for_updates: false` in `config.yaml` turns it off (on by default; the
  template spells it out).
- **What:** one `GET https://api.github.com/repos/mhvelplund/stl-browser/releases?per_page=30` (User-Agent
  `stl-browser`, `Accept: application/vnd.github+json`, 10 s timeout, `ureq` with rustls). Drafts, pre-releases and
  tags that aren't a plain `vX.Y.Z` are dropped. The newest release is offered when it is newer than the running
  version (`commands::app_version()`) and isn't the version stored in the settings key `update.skipped`.
- **Silent failures:** offline, a rate limit (an HTTP error), JSON of another shape, anything: nothing is shown and the
  reason goes to stderr (`update check failed: …`). The check never blocks or crashes the app.
- **Release notes:** a release's body is commitizen's notes for that version only, so the dialog shows one section per
  release newer than the running one, newest first, each parsed (`parse_notes`) into `### Heading` sections of `- `
  bullets. A bullet's leading `**scope**:` becomes `scope` (shown bold); an indented line continues the bullet; other
  headings and text are dropped. Bullets before any `###` heading go under "Changes". The notes are rendered as
  text, never as HTML.
- **Not now** closes the dialog until the next start. **Skip this version** stores the offered version in
  `update.skipped`; a later, newer release is offered again and lists every change since the running version.
- **Update now** (`install_update`) downloads the platform's installer from the offered release, picked in Rust
  (`installer_name`: `stl-browser_<v>_x64-setup.exe` on Windows, `stl-browser_<v>_universal.dmg` on macOS), so the UI
  never names a URL to download or run. It goes to `stl-browser-update/` in the OS temp folder (through a `.part` file,
  with `update-progress { received, total }` events every half megabyte), is opened with the opener plugin (the NSIS
  setup runs, a DMG mounts in Finder), and the app quits. With no installer for this OS (other targets, or a release
  without the asset), or when the download or launch fails, the release page opens in the browser instead and the
  dialog closes with a note in the status bar.
- **Download timeouts:** no total limit, so a slow link that keeps delivering finishes. A stalled one fails and falls
  back to the release page: 15 s to resolve the host, 15 s to connect (TLS included), 30 s for the response headers,
  and 30 s for any one read of the body (`ureq`'s `timeout_resolve`, `timeout_connect`, `timeout_recv_response`,
  `timeout_per_read`).
- **Cancel:** while downloading, Cancel or Escape calls `cancel_update`, which sets `AppState::cancel_update`, and the
  dialog closes at once. The download checks the flag before each 64 KiB chunk, deletes its `.part` file and
  `install_update` answers `"cancelled"`: nothing is launched and the release page isn't opened. A download that
  finishes just as the user cancels is deleted, not run. Each Update now clears the flag first.

## Reveal in Explorer / Finder / File System

Right-click → **Reveal in Explorer** (Windows), **Reveal in Finder** (macOS) or **Reveal in File System** (other
targets; the text comes from `reveal_menu_label`, not the user agent) opens the OS file manager on the folder that holds
the item, with the item selected (`reveal.rs`, command `reveal`).

- **Which items:** one tile or search hit; not offered on a multi-selection. Locked archives are included (the archive
  is on disk). The command looks the node up by folder path and name (like `open_file`), so a stale name is an error
  ("Could not reveal: …" in the status bar). It works during an index run, from the old tree.
- **Several real paths:** a merged folder (names that differ only in case) with several real paths opens one window per real path. Paths that lead to the
  same place are opened once (case-insensitive).
- **Windows:** `reveal_candidates` turns a real path (`D:\x\Pack.zip!Inner/model.zip!folder/body.stl`) into shell
  paths, deepest first: every `!` and `/` after the disk part becomes `\` (`…\Pack.zip\Inner\model.zip\folder\body.stl`),
  then cut back one archive level at a time down to the archive on disk. The path only goes inside zips (`.zip`, any
  case): it ends at the first archive that is not a zip, so `D:\x\Pack.rar!Inner/model.zip!folder/body.stl` reveals
  `D:\x\Pack.rar` and `D:\x\Pack.zip!~Folder/Kit.rar!a.stl` reveals `…\Pack.zip\~Folder\Kit.rar`, then `…\Pack.zip`.
  Recent Windows builds parse paths inside RAR and 7z files, but opening one needs an app associated with the archive
  type, and without one the shell shows a modal "no app associated" error instead of failing, so no fallback would
  run. A `!` only counts as an archive boundary after an archive name (as in `disk_part`); a trailing `/` or `!` of a
  folder is ignored. Each candidate goes through `SHParseDisplayName` and `SHOpenFolderAndSelectItems` (selecting the
  item in its parent); the first the shell accepts wins. (`tauri_plugin_opener::reveal_item_in_dir` canonicalizes
  paths, so it can't go inside a zip.) A file or folder inside a zip is revealed in place, a member of an archive nested
  in a zip falls back to the nested archive selected in its folder. Each window runs on its own thread with COM
  initialised (apartment-threaded).
- **macOS and other targets:** the file or archive on disk is revealed with `tauri_plugin_opener::reveal_item_in_dir`;
  Finder and other file managers can't browse into archives. One window per distinct file on disk.

## Delete

Right-click → **Delete** (on a tile, a search hit or a duplicate hit), or **Delete N items** on a selection, or the
**Del** key (Cmd+Backspace on macOS) with one or more items selected, in a listing or in the results, deletes them
after one confirmation for the whole set (`delete.rs`, commands `delete_plan` and `delete_items`; archive rewriting in
`stl-scan::rewrite`).

- **Targets** are `Target { path, name }`, as for drag and Extract to…, resolved with `nodes_for` (a target inside
  another target is dropped), so search and duplicate hits from many folders go together. Locked archives are
  targets like any other item.
- **Real paths:** each item's real paths are what is deleted. A merged folder (names that differ only in case) stands
  for all of its real paths, and all of them go. Real paths are deduplicated, and one inside another is dropped
  (`delete::dedupe`, also used for the rescan scope): inside means below a `\` or `/`, or below a `!` that follows an
  archive name, so sibling folders `Grove` and `Grove!extra` are both kept. The part on disk is compared without case (as Windows and macOS do), the paths inside an archive with case (`Orc/` and
  `orc/` are two folders in a zip).
- **Split at archive boundaries** (`browse::segments`, shared with Reveal): a real path with no `!` boundary is a file,
  folder or whole archive on disk. Otherwise it is a member (file, folder, or nested archive) of the archive on disk,
  with the path inside each nested level.
- **On disk**, the item goes to the **Recycle Bin** on Windows (`SHFileOperationW` with `FOF_ALLOWUNDO`; where a drive
  has no recycle bin, `FOF_WANTNUKEWARNING` makes Windows ask before deleting for good) or the **Trash** on macOS
  (`NSFileManager trashItemAtURL`). Other targets delete for good (`delete::to_bin`).
- **Inside archives:** ZIP and 7Z, nested ones too. All the members to delete from one archive on disk are grouped
  into one `Edit` tree, and the archive is rewritten once: each nested level that holds a change is read (in memory up
  to 256 MiB, else a temp file), rewritten to a temp file and verified, then stored in its parent under its raw name,
  up to the archive on disk. A folder removes every member below it; member names with `\` match their `/` paths.
  - ZIP members that stay are copied raw (`raw_copy_file`): no recompression, lossless and fast. The archive comment
    is kept.
  - 7Z members that stay are decoded and encoded again (LZMA2, one pass, not solid), so a big 7z takes a while.
- **Atomic replace** (`rewrite::replace_archive`): the new archive is written to `.<name>.stl-browser-<pid>-<n>.part`
  in the same folder, flushed to disk and verified (it opens and lists the expected number of files). Only then does
  the original go to the bin, and the new file is renamed into its place. If building or verifying fails, or the bin
  refuses, the original is untouched and the temp file is removed (a drop guard removes it on any early return or
  panic, unless it was renamed into place). Once the original has gone to the bin, the new copy is never removed: the
  rename is tried 5 times, 200 ms apart (an antivirus or indexer briefly holding the file is the usual cause), and if
  it still fails the copy is kept and the error gives its full path so it can be renamed by hand ("…: the new copy
  could not be put in its place (…); it was kept as <temp path>; the original is in the Recycle Bin"). The bin's name
  comes from the plan (`delete::bin_name`); on targets without a bin, where the original is deleted for good, the
  error leaves that last part out. A removal that matches no member (the archive changed since it was
  indexed) is an error, and that archive is left alone.
- **RAR:** anything whose real path goes *into* a RAR, at any depth, is refused before anything is touched, naming the
  item and the RAR ("… is inside the RAR archive Pack.rar: files inside RAR archives can't be deleted"). A RAR on
  disk is deleted whole, and a RAR nested in a zip or 7z is removed as a member of it. Other archive kinds are refused
  the same way.
- **Multi-part RAR:** discovery skips the continuation volumes (`.partN.rar`, N ≠ 1), so a split RAR shows as its first
  volume only. Deleting that one also takes the other volumes beside it with the same name (`names::rar_volume`: any
  padding, case ignored; `Kit.part01.rar` brings `Kit.part02.rar` and `kit.PART3.rar`, not `Kitten.part02.rar`). They
  join the item's real paths, so the confirmation names them, and the size, and each goes to the bin as a disk item.
- **Locked archives** are deleted whole: on disk, or as a member of an unlocked zip or 7z. A member is removed or kept
  by its name only, so a locked archive is never opened or decrypted.
- **Library folders** (volumes, the added roots) can't be deleted; the plan is refused. A root inside another root
  also shows as an ordinary folder of the outer volume (see Overlapping roots), so any path on disk that is a root
  from the `roots` table, or holds one, is refused too, naming the folder ("… holds <root>, a folder added to the
  library"). The check (`delete::holds`) ignores case and the separator and stops at a name boundary: `D:\Lib\Coll`
  holds `D:\Lib\Coll\x` but not `D:\Lib\Collection`.
- **Plan first:** `delete_plan` resolves the targets, splits the real paths and checks everything (RAR, missing files,
  volumes and roots) without touching anything. It is what the confirmation shows: the items with their real paths, the total
  size (files, folders and archives on disk as they are on disk, archive members by their unpacked size), each archive
  that will be rewritten (every nested level by its real path), the merged folders, and where things go (`bin`).
  `delete_items` plans again from the current tree, so nothing runs if the plan fails.
- **Busy:** refused while an index run or an extraction is busy (the menu entry is left out then). `delete_items`
  claims the index guard (`try_begin_index`) for the whole delete, so no run can start in between.
- **Errors:** each disk item and each archive succeeds or fails on its own; the rest still go. A panic (in an archive
  parser, say) is caught per disk item and per archive and becomes "<path>: internal error" for that one only, so the
  counts stay right.
  `DeleteDone { items, deleted, total, errors }` counts real paths. The status bar shows "Deleted N items", or
  "Deleted k of n · <first error>" / "Could not delete: <error>".
- **Rescan:** under the same guard, a scoped index run (`indexer::start_index_with`) over the folders that held deleted
  disk items and the rewritten archives (none inside another) follows, so `index-done` refreshes the listing, an open
  search and the duplicates, and the selection is pruned.
- **User data is kept:** tags, hidden flags and chosen thumbnails of deleted paths stay (like any vanished path), so
  restoring from the bin brings them back.

## Search

- **Scope:** the folder open when the search bar opened, and everything below it, never the folder itself. If the
  scope vanished after a re-index, the search falls back to the deepest existing folder and reports it (`Found.path`).
- **Modes** (`stl_core::vtree::search::Matcher`):
  - **Free** (the default): the query's characters appear in order, matched greedily, leftmost first. Adjacent matched
    characters merge into one range.
  - **Word**: the leftmost occurrence of the query as a substring.
  - **Regexp**: the Rust `regex` crate, unanchored. A bad pattern is an error shown in the bar. A zero-width match is a
    hit with no marks.
  - Case-insensitive matching compares per character, so ranges stay aligned. Marks are **char** (Unicode scalar)
    ranges `[start, end)` into the displayed name.
- **What is matched:** `Node.label`, the disk or archive name with its case; the Aa (case) toggle makes the match
  case-sensitive. Marks are kept only when the lowercase label is a prefix of the shown name, so clash suffixes are
  fine.
- **Results:** depth-first in tree order, at most 1000 (`SEARCH_LIMIT`, with a "showing first 1000" note). Nodes the
  ending filter doesn't show, and everything below them, are skipped, and so are [hidden items](#hidden-items) unless
  Show hidden is on or the query has a `hidden:` term. Each `Hit` flattens an `Item` (thumbnails, carousel, tags) and adds
  `parent` (full segments) and `marks`, so open, drag and extract work with `(parent, name)`.
- **UI rules:** queries are debounced 120 ms and stale replies are dropped with a sequence counter. `index-done`
  re-runs an open search. Navigating (crumb, Up, Back) closes search first. Double-clicking a
  folder hit opens it and closes search, and Back returns. Double-clicking a file hit goes to its folder with the file
  selected and scrolled into view, and right-click → Open still opens it. Hits are tiles by default, and a button
  switches to a compact list (remembered).
- **Tag terms:** see [Tags](#tags). `supported:yes|no` and `hidden:yes|no` are flag terms.

## Find duplicates

Finds archives with the same content under different names (the same zip imported twice). It is a toolbar button next
to Search that behaves like a search: the results replace the grid, as tiles or the compact list, with the same open,
drag, extract, tag and hide actions.

- **What counts as a duplicate** (`stl_core::vtree::dupes`): two archives whose *direct members* have the same
  multiset of `(size, CRC32)`. Member paths, archive names and folders don't count, and the CRCs are of the
  uncompressed data, so a renamed copy, a re-packed copy (other compression) or the same files as zip and rar match.
  Outer archives and nested archives both take part; a nested archive is one direct member of its parent (with its own
  size and CRC) and an archive of its own, so an inner archive that was copied somewhere else is found, and two outer
  archives holding the same inner archive next to different files are not duplicates.
- **Left out** (too weak or nothing to compare): archives without a member of size > 0 with a CRC (empty archives and
  archives of zero-byte files); archives where any non-empty member has no CRC (some 7z); locked archives, folders of
  loose files and sources that failed to list (they have no entries).
- **Nested sets under duplicate parents are suppressed:** a set whose every copy lies inside a copy of one same other
  set (just the inner archives of duplicated outer archives) is not shown. This is judged on the copies in scope and
  visible, so an inner copy elsewhere keeps its set.
- **Data:** no schema change and no hashing of archives. `stl_index::dupes::load` reads `entries` once and groups them
  into archives (an archive's members are the entries whose `chain` is its own plus one); `AppState::dupes` keeps the
  archives and the groups, built on the first use and valid for the Files tree they were built for, so an index run
  replaces them with the tree.
- **Scope:** like search, the folder open when the button was pressed and everything below it, never the folder itself,
  with the same fallback to the deepest existing folder (`Duplicates.path`). A set shows when two or more copies are in
  scope, and only those are listed. Archives are matched to Files nodes by node key (`f:<source path>|<path inside>`), and one archive reached twice through an inner
  root counts once.
- **Hidden items:** with Show hidden off, hidden archives and archives under hidden items neither count nor show, so a
  set needs two visible copies. With Show hidden on all count and hidden copies are dimmed (`Item.hide`).
- **Results:** one section per set, headed `N copies · <size>` (the total size of the members, the same for every
  copy), largest first, copies by parent path then name. At most `SEARCH_LIMIT` hits, whole sets only (the first set is
  always listed), with the note "showing first 1000" when sets were left out. Each hit is the archive's own tile
  (`Hit`, no marks) with its parent path, so open, reveal, drag, Extract to…, tags and Hide work with `(parent, name)`.
- **UI rules:** the results close on navigation (crumb, Up, Back), re-run on `index-done`, after a
  tag edit and when Show hidden flips. Double-clicking a hit opens the archive as a folder and closes the results
  (Back returns). It is exclusive with the search bar: opening one closes the other. Esc clears the selection, then
  closes the results.

## Folder info box

Resting the pointer on a folder-like item shows a box with three sections split by lines: the item's real paths, a
summary (`N files · X.X MB`) and the tags found on its files. Files and padlock items keep the plain path tooltip.

- **Which items:** every folder-like item (volume, folder, archive), in listings, search results (tiles and list rows) and duplicate results.
- **What is counted** (`stl_core::vtree::info`, command `folder_info(path, name, show_hidden)`; `name == ""` is the
  folder at `path`): the mesh files at or below the item, exactly the leaves `Counts.files` counts (`model` and `scene`
  files), so the box's file count equals the tile's `files`. The size is the sum of their `entries.size` (`Info.size`,
  set from the index; a file without a size adds nothing). It is computed on demand by walking the subtree once, not
  stored, and not filtered by the shown file endings (like the tile counts).
- **Hidden items** are skipped with the same rule as listings and counts (`Hide::skips`): with Show hidden off, hidden
  files and folders are neither counted nor sized, and an item that is hidden itself (a `hidden:` search hit) shows what
  it holds. With Show hidden on they are counted, and show up as a `Hidden` row.
- **Tags** are counted per file: a file has the tags it has itself (`visible_own`) plus everything inherited from the
  folders above it, including those above the hovered item, from the tree root down (`inherited_along`, `Inherited::push`).
  So the user-override rule of search and dots holds: generated tags of a kind a user-set value above has set are not
  counted. A tag counts once per file. The flags are rows too: `Supported` (the flag on the file, or from a folder above)
  and `Hidden` (the file or a folder above is hidden).
- **Rows:** one row per tag, a dot in the kind's colour, the name and `× n` (the files that have it), in two columns,
  ordered by kind (user, supported, creator, edition, hidden), then count (most first), then name. At most 8 rows show,
  followed by a line `+k more` for the rest. With no tagged files there is no third section; with no mesh files the
  summary reads `0 files · 0 MB`.
- **Size text** (`info.ts` `formatMB`): decimal megabytes with one decimal (`315.4 MB`), `0 MB` for nothing and
  `< 0.1 MB` for a tiny non-zero sum.
- **Timing and closing:** the box opens when the pointer has rested on the item for 500 ms (a few pixels of jitter don't
  restart the wait) and closes on leave, press, scroll, wheel, key, context menu, drag start and window blur, and while
  the pointer is over the tile's tag dots (which have their own popover). It never takes the pointer. Until the answer
  arrives the summary reads `…`; if the answer fails (the folder vanished) the paths stay and nothing else shows. It
  opens beside the pointer and flips or slides to stay inside the window.
- **Answers are cached in the UI** per (listing path, name, Show hidden) (`infocache.ts`) and forgotten on
  `index-done` and after any tag or hide edit (`add_tag`, `remove_tag`, `hide_tag`, `unhide_tag`, `edit_tags`). An
  answer that was still on its way at that moment is returned but not kept, and the box drops an answer for an item it
  no longer shows.

## Tags

### Kinds

- **User tags** are free-form labels (green).
- **Generated tags** come from the index, each kind with its own colour:
  - **Supported** (yellow): a flag, not a value (see below);
  - **creator** (red): the parser's designer handle;
  - **edition** (purple): `5e`.
- Dot and pill order: user, support, creator, edition (`TagKind`'s `Ord`).
- **Creator can be set by the user.** A set value replaces that kind's generated values on that item, keeps the
  kind's colour and gets a pencil mark. At most one user-set value per item, so setting a new one replaces the old.
  Edition can't be set, only hidden.
- **Supported is an on/off flag** (`TagKind::Support` with the one name `supported`, `tags::SUPPORTED`; `tags::Flag`
  names the flag, its search prefix and its kind). Off is the default and is simply "no tag". The user toggles it in
  the tag panel and it is not offered in the tag-kind menu. `tagstore` refuses any other name of the support kind.
- **Not to be confused with hidden items.** A *hidden tag* is a generated tag the user removed from one item
  (`hidden_tags`, `UserTags::hidden`, `hide_tag`, the panel's "Removed tags"). A *hidden item* is a file, folder or
  archive the user hid with the Hidden flag; see [Hidden items](#hidden-items). The Hidden flag is a tag kind
  (`TagKind::Hidden`) only for storage: it never counts as an ordinary tag.
- **A wrong generated tag can be hidden** per item. Hiding `supported` on a variant folder turns the flag off there
  (`supported:yes` skips the folder), but the files inside keep their own generated flag.

### Generated tags (`vtree/tags.rs`, `vtree/models.rs`, `views.rs`)

The resolver ([`archive-patterns.md`](archive-patterns.md)) runs on every index run and fills the resolved
tables. Its model tree (`views::models_view`, built by `vtree/models.rs`) is not shown in the app: `build_views` builds
it only to compute generated tags, copies them onto the Files tree and drops it.

- Built with the Files tree into `Info.tags` and never stored.
- **Variant folders** get the Supported flag when the atoms of their label (`variant_tags`: split on `+`) include
  `supported`, `lychee` or `chitubox` (the last two are slicer formats, so they imply support). `unsupported` gives
  nothing and wins over the others in the same label. Anything else, such as `finished` or a scale like `32mm`, is
  ignored. **Files** get the same from their `model_files.variant` (printable files only).
- **Models** (in the internal tree) get creator and edition from their columns, plus the flag when every variant has
  it. A model with no variants, or with an unsupported variant, doesn't get it; its supported variant folders and files
  carry their own. **Groups** get creator and edition from `groups.attrs` JSON.
- **Files nodes** copy tags from the model tree's nodes (`copy_tags`). Leaves match on the same `f:` key. Folders take
  the tags their matching model-tree nodes (same tag key) have in common. Only Model, Variant and File nodes, and Group
  or Collection nodes that have tags, take part. So a model folder whose one variant is `Supported/` shows the flag on
  the `supported` folder and its files, not on the model's own folder (the resolver's model node has the variant
  folder as its real path).

### Storage and keys (`tagstore.rs`, schema v8)

- `tags(kind, name)` + `node_tags(tag_key, tag_id)` hold user tags and user-set values. `hidden_tags(tag_key, kind,
  name)` holds hides. These are user data, never rebuilt. Rows for vanished paths are kept, and a `tags` row with no
  `node_tags` left is deleted.
- **The flag in storage:** on = a `node_tags` row (`support`/`supported`, user-set) or a generated tag; off = no tag, or
  a `hidden_tags` row over a generated one. Migration v8 turned the old values into this: a user-set `unsupported`
  became a hide of `supported`, `lychee` and `chitubox` became a user-set `supported`, and the old names and their
  hides were dropped. The Hidden flag of hidden items is stored in the same tables: kind `hidden`, name `hidden`.
- **Names are normalised:** trimmed, lowercased, whitespace runs collapsed (`tags::normalize`). Empty names are refused.
- **The tag key** is `r:` + the real path, lowercased, with `/` turned into `\` and a trailing `\` trimmed
  (`tag_key`). Real paths, not `f:` node keys, so a tag survives adding an outer root (which makes an inner-root
  volume showing the same folder) and means the same thing on both. A merged
  folder is written under each of its real paths and read as the union.
- **Shadowed nodes** (subfolders whose real paths are all their parent's; rare in the Files tree) delegate user tags to their owner; see "Tag
  keys" in [`virtual-tree.md`](virtual-tree.md). Edits on a shadowed node are refused ("`<name>` shares its folder with
  `<owner>`; tag `<owner>` instead"), and the panel offers the owner as a button. A write to a node with no real path is
  an error ("can't be tagged").

### Effective tags and search

- **Effective tags** of a node = generated − hidden − generated kinds overridden by a user-set value + user-set
  (`UserTags::effective`; the flag has no competing values, so it is on when generated and not hidden, or user-set).
  An item's own tags show as solid dots and pills.
- **Inherited dots:** an item also shows the tags it inherits from the folders above it, from the tree root down to its
  parent, in listings and in search results (a hit inherits from all its ancestors, not only from the search scope).
  `Item.tags` is the item's own effective tags *as visible under its ancestors*: generated tags of a kind a folder above
  set by the user are left out (the same override rule as search). `Item.inherited` is what the folders above pass
  down (`Inherited`, which also drops generated tags masked further down), minus the tags the item already has (same
  kind and name; own wins, so a flag the item has itself is not repeated). There is one dot per kind: solid when the
  item has a tag of the kind, dotted when only a folder above does. All kinds inherit: user tags, Supported, creator and
  edition. The tag panel is unaffected: it reads `node_tags`/`nodes_tags`, whose `own` is unmasked.
- **Reuse (`stl-core` `vtree/search.rs`, `browse.rs`):** `Inherited` is the ancestors' set. `Inherited::tags()` lists
  it sorted, `visible_own(own)` masks the item's generated tags, and `split(own)` gives `(visible own, inherited extra)`.
  `browse::inherited_along(tree, path, user)` computes it for a folder, once per listing and shared by all its items.
  In search the walk keeps a chain of ancestors whose sets are built lazily and cached, so a hit's `inherited` costs
  one push per new folder, and tag lookups happen only for folders above hits (or above everything, with tag terms).
- **Query parsing** (`parse_query`): `tag:word`, `tag:"two words"` and `supported:yes|no` terms are split out, also in
  Regexp mode. The prefixes are case-insensitive and count only at the start of a term (`stag:x` is name text). An
  unterminated quote takes the rest of the string, and a bare `tag:` or a `supported:` with anything but `yes` or `no`
  is ignored. The remaining text is joined with single spaces. `ParsedQuery` has `tags` and `flags`.
- **Tag matching:** a `tag:` term matches a tag of any kind except the flag by name (`tag:supported` finds nothing; the
  flag has its own prefix), and hidden tags never match. Every term must hold. Inheritance (`Inherited`) carries the
  effective tags of all ancestors from the tree root, not only from the scope. A node passes when its own tags plus
  the inherited ones cover every term. **A user-set creator overrides everything below it:** below an ancestor with a
  user-set creator, generated creators stop matching. The flag is never overridden, it only turns on.
- **`supported:yes`** passes a node that has the flag or inherits it from an ancestor, like a tag term.
- **`supported:no`** passes a node when neither it nor any ancestor nor any descendant has the flag, and it holds at
  least one printable file (a File node of kind model or scene). So `supported:no` alone lists the topmost folders
  whose whole content is unsupported: a folder with mixed variants isn't a hit but its unsupported variant folder is,
  and folders without printable files never are. The subtree facts are memoised per node for the search (inner-root
  volumes make the tree a DAG), and only when a `no` term is present. `yes` and `no`
  together find nothing.
- **Topmost match:** a search of only tag and flag terms lists the topmost passing nodes and doesn't descend below a
  hit. With a name term too, a hit must match the name and pass the terms, and the walk descends. Searching inside a
  folder that already has the tag or the flag returns its direct children. An empty query with no tag or flag terms
  returns nothing.
- **Completion** (`tagcomplete.ts`): once the term under the caret is `tag:` plus one character, the bar lists known
  names (`all_tags`, deduped across kinds, flag excluded) with that prefix. After `supported:` it lists `yes` and `no`
  with nothing typed yet, narrowed by what is typed. Up/Down select, Tab or a click replaces the whole term (a tag
  quoted when the name has a space, plus one space), and Esc closes the list before it closes search. The list reloads
  when the search field gets focus.

### Commands

- One node is addressed as `(path, name)`, where `name == ""` means the folder at `path` itself.
- `node_tags` returns `own`, `inherited` (each ancestor's own effective tags, root down to the parent, with that
  folder's path as `from`) and `hidden`. `add_tag`, `remove_tag`, `hide_tag` and `unhide_tag` take `kind` and `tag`.
  `all_tags` returns the stored names plus the distinct generated names of the internal model tree
  (`Views::generated`), without the flag.
- **Toggling Supported** uses `edit_tags` with kind `support` and tag `supported`: on is `fill` (unhide where hidden,
  else set), off is `remove` (delete the user-set one and hide the generated one). It works on one item or a
  selection.
- `Item.tags` (`TagView { kind, name, byUser }`) is the node's own effective tags. User tags and hides are read per
  call, like `selected_thumb`, so an edit needs no tree rebuild. Editing during an index run is allowed, because keys
  are paths, not entry ids.

## Hidden items

A file, folder, archive or padlock item can be **hidden**. Hiding applies to everything below it, and hidden
items are left out unless the toolbar's **Show hidden** is on. (Not to be confused with *hidden tags*, the generated
tags the user removed; see [Tags](#kinds).)

- **Storage:** a user-set flag in `node_tags`: tag kind `hidden`, the one name `hidden` (`TagKind::Hidden`,
  `Flag::Hidden`, `tags::HIDDEN`; `tagstore` refuses any other name, and refuses to "hide a tag" of that kind). It is
  keyed by tag key (real path), so it survives re-indexing. No schema change.
- **Not an ordinary tag:** `UserTags::effective` leaves it out, so it never appears among an item's tags, in `tag:`
  matching, in `all_tags` or in the panel's pills. `UserTags::hidden_items()` gives the set of hidden keys
  (`vtree/hide.rs`, `HiddenItems`).
- **Which nodes are hidden** (`HiddenItems::is_hidden`): the node has tag keys and *every* one equals a hidden key or
  lies below one. "Below" is a prefix cut at `\` or `!`, so `r:c:\lib\pack.zip` covers `r:c:\lib\pack.zip!a\b.stl` and
  `r:c:\lib\pack.zip\x` but not `r:c:\lib\pack.zip2`. "Every key" matters for a folder merged from several
  real paths: it is hidden only when all of them are.
- **Own or inherited** (`hide_state`): **own** when every key of the node is itself a hidden key (the Hidden checkbox
  is checked); **inherited** when it is hidden only through a folder above or through its real path. Shadowed nodes
  share their owner's keys, so they follow the owner, and editing them is refused as for tags.
- **Toggling** uses `edit_tags` with kind `hidden` and tag `hidden`: on is `fill` (or `add`), off is `remove`. A target
  that is already own-hidden isn't counted as changed by an on, and an off on one that is only inherited-hidden does
  nothing (the checkbox shows unchecked with "Hidden via <folder>").
- **Show hidden off** (the default; passed as `show_hidden` to `list_folder`, `search`, `begin_drag`, `extract_to`; the
  backend keeps no global state for it). `browse::Hide` carries the hidden set, the toggle and the pruned counts:
  - listings leave hidden items out, and `Item.children` doesn't count them;
  - the counts of items and of the listed folder leave out hidden subtrees (`counts_visible`; a hidden node keeps its
    own counts). They are computed once per tree and set of hidden keys and cached in `AppState` (`hide()`), valid
    while the tree and the set's fingerprint are the same, so any flag edit or index run invalidates them by itself;
  - carousels leave out the pictures of hidden descendants, and a saved picture that is hidden falls back to the
    default;
  - walking a path (`Hide::walk`) treats a hidden folder as missing, so turning Show hidden off inside a hidden folder
    lists the deepest visible folder above it;
  - a hidden folder's own contents are not left out of the folder (`Hide::skips(parent, child)` is false when the
    parent is hidden), so a hidden item found by a `hidden:` search shows its real counts and pictures.
- **Search:** with Show hidden off, hidden nodes are neither hits nor descended into. `hidden:yes` passes hidden nodes
  (topmost, like `supported:yes`) and `hidden:no` the ones that aren't hidden, here or above; unlike `supported:no`
  it needs no look below and no printable file. **A `hidden:` term overrides the toggle:** with any `hidden:` term
  the search walks hidden nodes too, so `hidden:yes` finds hidden items with Show hidden off. The walk gets the flag as
  a synthetic tag on hidden nodes (`HiddenItems::with_flag`), so it is inherited down like Supported; `Inherited`
  keeps it out of the tag lists and answers `is_hidden()`. The override only steers the walk: hits are built with the
  real hide state, so a visible folder hit has the same pruned counts and carousel as in the folder listing.
- **Show hidden on:** everything is listed. `Item.hide` is `"own"`, `"inherited"` or null; the tile or row is dimmed to
  45 % and gets the hidden dot (see [ui.md](ui.md)). Hits from a `hidden:` search carry `hide` too.
- **Drag and Extract to…:** with Show hidden off, hidden items *below* the targets are left out
  (`export_plan_hiding`), and the files left out are counted (`ExportPlan.hidden`; `DragInfo.hidden` and
  `ExtractDone.hidden`). The user is told in the status bar, not in a dialog: "N hidden files left out of the drag
  (Show hidden is off)", or "· N hidden files left out (Show hidden is off)" after an extraction. A target the user
  chose is always written, even when it is hidden itself (for example a `hidden:yes` hit), and a hidden target is
  written whole.
- **Tag panel and menu:** the Hidden checkbox sits below Supported, for one item or a selection. Right-click offers
  **Hide** or **Unhide** for the selection (Unhide when every selected item is hidden itself). After hiding with Show
  hidden off the items leave the listing and the selection is pruned.
- **Commands:** `node_tags` returns `hide` and `hideFrom` (the folder above that hides it, if any); `nodes_tags`
  returns `hide` per target.

## Multi-select

- **Gestures** (tile grid, grid results and the result list): click selects one; Ctrl-click toggles; Shift-click
  selects the range from the anchor in display order; Ctrl+Shift-click adds that range. Pressing on empty space and
  dragging draws a rubber band (Ctrl adds to the selection made before the band). A click on empty space clears the
  selection. Ctrl+A selects everything shown, and Esc clears (only outside inputs; an open menu closes first). In the
  result list a band starts only off the rows.
- **Selection model** (`selection.ts`): an immutable `{ ids, anchor }` with `click`, `band`, `all`, `prune` and
  `focus`. Ids are `item.name` in listings and `hitId(h)` in results. `focus` keeps the selection when right-clicking or
  dragging a selected item, else selects just that one.
- **Rubber band** (`band.ts`, `bandgesture.ts`): hit-tested from the grid geometry (`gridHits`: cols, tile, gap, pad,
  row height; `listHits` for rows), not from DOM elements, so rows scrolled past count in the virtualized grid. It
  auto-scrolls near the top and bottom edges.
- **Lifetime:** navigation and a new query, scope or mode clear the selection. The refresh after a tag
  edit or an index run keeps it, minus items that are gone (`prune`).
- **Single-item behaviour stays as it is:** plain click, double-click open, the 6 px drag, carousel arrows,
  right-click, and the one-item tag panel. Open, Reveal, Rescan and Use as folder thumbnail are single-item only.

### Bulk tags

- `nodes_tags(targets)` returns `TargetTags { own, hidden, editable, covered }` per target. `editable` = has tag
  keys and no owner. `covered` = not editable because its owner is among the targets.
- `edit_tags(targets, op, kind, tag)` → `{ changed, skipped }`. Not-editable targets are skipped, and counted
  only if not covered. Per target:
  - `add`: add the value (single-value kinds replace).
  - `remove`: delete the user-set value and hide the generated one, whichever are present.
  - `fill` (for items lacking it): unhide where hidden, else add.
  - `edition` can't be added or filled; it is an error before any write.
- **The panel** (`mergeTags` in `tags.ts`, over editable targets only) shows tags every item has as solid pills and the
  rest faded with a `k of N` tooltip. Clicking a faded pill fills it, and × removes it everywhere it is. "From folders
  above" and "Removed tags" show only for a single item. Skipped items show the hint "N items share a folder with another item
  and are skipped"; when every item is skipped, editing is disabled.
