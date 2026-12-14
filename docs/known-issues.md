# Known issues and open ideas

These are known problems that are not fixed yet, grouped by area. Remove an item when you fix it, and add new ones
when a review defers them.

## Scanning and indexing

- **Slow ZIP opening.** Opening a ZIP reads every local file header twice. This is slow on network drives, and one bad
  header fails the whole archive.
- **Peak memory.** In-memory nested archives can peak at about 1.5 GiB in the worst case (3 levels × buffer growth).
- **Nested-archive warnings are not stored**, so the UI can't show which nested archives were skipped.
- **Stop waits for the current source.** Listing one big archive can't be interrupted part-way.
- **Adding an outer root after an inner one** re-reads every archive, because the cache lookup filters on `root_id`.
  The result is correct but slow, and there is no test.
- **Adding an outer root changes the resolution unit** of the inner content: it all becomes one collection, which can
  change the generated tags the resolver gives it. User tags are keyed by real path and don't change.
- **Old `selected_thumb` rows with `m:` keys** (thumbnail choices made in the removed Models view) are kept but never
  read, and nothing cleans them up.
- **Duplicate roots already in an old DB** (`D:\Models` and `d:\models\`) are never merged. New ones are refused.
- **A source that keeps failing** makes its collection re-resolve on every run (about 0.1 s per collection).
- **A rescan of a folder that was renamed on disk** deletes its sources, but the new name is outside the scope and isn't
  added. Its models are gone until a parent folder is rescanned.
- **Edge cases:**
  - A file deleted between discovery and listing fails its folder source.
  - Paths that aren't valid Unicode are stored lossily.
  - A DB from a newer app version opens without a warning.
- **Missing indexes:** `sources(root_id, collection)` and `assets(group_id)`.
- **Missing tests:** Cyrillic paths end-to-end; multi-volume, solid and password-protected RAR (RAR fixtures can't be
  made without WinRAR; password-protected ZIP and 7Z are tested).

## Resolver

- **`parse_name` compiles a regex on every call.**
- **ASCII-only digit checks** (`is_digits`, the designer-tag test). Sources with no collection are skipped.
- **Same-stem archives merge** (`X.zip` + `x.rar` become one model in the internal model tree), as in the prototype,
  so both archives get that model's generated tags. The Files tree keeps them apart (`x_1`/`x_2`).
- **The resolver only feeds generated tags now**, but it still runs on every index run and its model tree is built with
  every Files tree (then dropped), which costs index time and a moment of memory for little: three tag kinds.
- **A model's tags land where the resolver put the model's real path.** A model whose only variant is `Supported/` has
  the variant folder as its real path, so the `supported` folder (and its files) gets the flag, not the model's own
  folder; `supported:yes` lists the variant folder.
- **The default shown endings leave out some kinds the resolver knows** (`ply ztl zpr step stp`,
  `cbddlp goo pwmo pwms`, `rtf`), so a folder holding only those shows a file count but opens empty.

## App and startup

- **The startup error dialog** has never been exercised. `app_dir()` panics if `~/.stl-browser` can't be created.
- **`config.yaml` changes need a restart.** There is no settings UI.
- **Navigation can be lost under rapid input.** `nav` only changes when a listing arrives, so two quick Backspaces go
  up one level, and an `index-done` reload that lands mid-navigation drops the click.
- **`Listing.path` echoes the request's casing.** It's harmless today because the UI always sends tree names.
- **"files" means two things on screen.** The footer counts every indexed entry, while the title and tiles count only
  mesh files.
- **The footer and the index result still count models** (`Status.models`, `IndexDone.models`): the resolver's models,
  which the app no longer shows.
- **Selecting a tile hides the last index result** in the status bar until the selection clears.
- **Folders that hold only hidden files** show as empty folders.

## Update check

- **No signature check of the download.** Update now trusts GitHub over TLS; the installer isn't verified against a
  signature or checksum, and the Windows setup isn't code-signed, so SmartScreen may warn.
- **macOS Gatekeeper warns on the DMG.** The DMG is ad-hoc signed, not notarized, and the app is replaced by hand
  (drag to Applications). A real self-replacing updater (`tauri-plugin-updater`) would need a signing key in CI, `.sig`
  files and a `latest.json`.
- **Only the newest 30 releases are read.** A user more than 30 releases behind sees only their notes.
- **Not tried by hand yet:** the real GitHub request, a full download, the NSIS setup taking over from the running app,
  and the DMG opening. Tests cover everything around them with canned JSON.
- **The downloaded installer isn't cleaned up**: the copy in `stl-browser-update/` stays after it ran (a cancelled or
  failed download leaves nothing).
- **Cancel doesn't interrupt a blocked read**: the flag is checked between chunks, so on a stalled connection the
  backend stops only when the 30 s read timeout fires (the dialog has closed already).
- **Checking again needs a restart**; there is no "Check for updates" command.

## Thumbnails

- **Broken thumbnail images.** A thumbnail `<img>` that 404s shows the broken-image glyph: there is no `onerror`, and an
  `immutable` URL won't reload.
- **A composite whose cells all failed** shows four blank cells instead of the kind icon.
- **Skeleton flash after an index run.** The url map is cleared before the reload answers.
- **Image decoding is heavy.** It converts and resizes at full resolution, which costs a lot for 8k photos times the
  worker count.
- **The `thumb` protocol spawns one OS thread per request.** It should use `spawn_blocking`.
- **The queue builds a group key per queued job on every batch pop**, which is O(N) work under the lock.
- **Solid archives are decompressed once per 64-job batch**, and batches of one archive can run on several workers at
  once.
- **A NULL entry size becomes 0**, which bypasses the size caps. Archive listings always store sizes.
- **Orphaned cache files are never removed**, so the cache grows as archives change. Deleting `thumbs/` is always safe.
- **Carousels ask for up to 6 STL renders** as well as images, so a first visit renders more. Collecting pictures walks
  until both caps are reached. Both are fine on a large library so far.
- **Folders without images show their first mesh in tree order**, often a base or an arm. Picking the largest file would
  do better.
- **Not checked by hand:** thumbnails in the light theme, OBJ files from real data, padlock tiles next to
  thumbnails, the turntable on hover and a 3MF's carousel in the running app.
- **A mesh whose strip always fails** (a renderer panic) is re-read each time its folder is shown, since only a
  complete entry counts as cached.
- **A 3MF's carousel arrives after its still**, so its ‹ › arrows appear once the thumbnail answer comes in.
- **A 3MF without a picture has no thumbnail.** Rendering its mesh XML (objects split across `3D/Objects/*.model` in
  slicer files) is not built.

## Drag-out, Extract to… and opening files

- **macOS drags show no progress:** Finder shows no per-file progress for file promises, and the drag image is a
  generic icon per item.
- **A macOS drop target that never asks for the files** keeps the drag's read-ahead until the next drag.
- **Finder isn't told about a `name 2` copy.** A name taken between Finder's request and the write is saved as the next
  free name, but file promises have no way to report it, so Finder may select the old file.
- **Extract to… may act on the wrong folder.** It reads the current folder after the picker returns, and Backspace with
  the context menu open also navigates.
- **The status line lists every failed file**, so a source deleted since indexing can fill it with thousands of
  entries.
- **Closing the app during Extract to…** leaves `.part` files.
- **The app never learns how a drag ended.** A file that fails shows only in Explorer's own error dialog.
- **Stream edge cases:** `IStream::Read` doesn't check for a null buffer, and `CopyTo` drops bytes if the target
  accepts a short write.
- **Large drags:** the descriptor block is rebuilt on every `GetData` (about 60 MB per call at 100k files), and streams
  are staged in `%TEMP%`, so a file bigger than the free space on C: fails.
- **Reserved names:** `conin$`, `conout$` and the superscript `com¹` / `lpt¹` device names are not escaped.
- **A tiny race:** a button release between the button check and `DoDragDrop` drops onto whatever is under the cursor.
- **No drag image:** the drag shows only the cursor.
- **Swapped mouse buttons** have not been tested with the OLE key state.
- **Opening an archive member blocks its command** until the member is extracted, shows only "Opening …", and can't be
  stopped.
- **Reveal can't go inside archives on macOS and other targets:** Finder and the Linux file managers show the archive
  on disk, not the member. On Windows Explorer only goes inside zips: an archive nested in a zip is revealed as a
  member of the outer zip, and anything inside a RAR or 7z (at any depth) reveals the outermost archive that is not a
  zip, even where Explorer could browse it with an associated app. Reveal waits for Explorer on its own thread but gives no progress, and an item whose real path is gone
  (stale index) only reports the error.
- **Files opened from archives stay in `%TEMP%`** until the next app start, and one still open in its app then isn't
  deleted.

## Delete

- **Files inside RAR archives can't be deleted** (there is no RAR writer); they are refused up front. A whole RAR can.
- **Old-style split RARs** (`Kit.rar` + `Kit.r00`, `Kit.r01`…) are not known to discovery (only `.partN.rar` volumes
  are), so deleting `Kit.rar` leaves the `.rNN` volumes on disk.
- **Rewriting a 7z re-encodes everything kept**, one pass, LZMA2, not solid: slow for a big archive, the result can be
  bigger than the original, and the original's compression settings and solid blocks are not kept. ZIPs are copied
  raw.
- **No undo of a rewrite beyond the bin:** the original archive is in the Recycle Bin / Trash, so undo means restoring
  it by hand over the new one.
- **Rewriting needs room for a full copy** of the archive in its folder (and of each changed nested archive in the
  temp folder, or in memory up to 256 MiB).
- **No progress for a long delete:** the status bar says "Deleting…" until it is done, and it can't be stopped.
- **Network drives without a recycle bin:** Windows asks before deleting for good (`FOF_WANTNUKEWARNING`); that dialog
  has no owner window. Declining it counts as a failure, and an archive is left as it was.
- **The size is a mix:** files on disk count their disk size, archive members their unpacked size, and a locked archive
  inside another counts 0.
- **The macOS Trash path has not been tried on a Mac yet** (it compiles behind `cfg(target_os = "macos")`).
- **No test drives the UI**: the menu entry, the Del key and `DeleteDialog` were checked by type check and the
  pure-module tests (`delete.ts`) only. The real recycle bin is tried by an ignored test
  (`cargo test -p app --lib real_recycle_bin -- --ignored`).

## Accessibility and polish

- **Tab can't reach tiles outside the rendered rows**, and there are no arrow keys in the grid (and no keyboard-only
  selection moves).
- **The progress block's `role="status"`** announces every source.
- **Locked tiles are tinted, not dimmed.** After a fallback, the old scroll offset is restored.
- **Tag popover:** it may flash for a frame at the top-left, and it is mouse-only (the dots have only an
  `aria-label`).

## Tags and search

- **Tag search:**
  - `tag:"a"b` becomes the tag `a` plus the term `b`; this is unspecified.
  - The ancestor walk computes effective tags even when the query has no tag terms.
  - There are no tests for a tagged subtree skipped by the filter, the 1000-hit cap with tag terms, a user tag not
    masking a generated one, or an ancestor walk that stops at an unresolved segment.
  - `node_tags` echoes the caller's casing in `from`.
  - `tag:` terms collapse runs of whitespace in the name part of the query.
  - A user-set `unsupported` used to mask generated `supported` tags below it; the flag only turns on, so after the v8
    migration such a node is off itself but its supported variants below still match `supported:yes`.
  - `supported:no` walks the whole subtree of each candidate once (memoised), which is slow on a first search over a
    very large library.
- **Tag store:** an unknown kind in a row is dropped silently, `hide` accepts any kind but the Hidden flag, and a user tag on a vanished
  path is kept for good.
- **Generated tags:** the copy onto the Files tree (`copy_tags`) skips Image and Locked nodes when matching by path, and `groups.attrs` JSON
  parsing has no test. Suggestion de-duplication in the tag panel has no test.

## Hidden items

- **Opening a `hidden:` hit that is itself hidden** closes search and lists the deepest visible folder above it while
  Show hidden is off, because a hidden folder along a path counts as missing.
- **The prefix rule is textual:** a folder named with a `!` is cut at it like an archive boundary, which can only hide
  more than intended when a hidden key equals the part before it.
- **No test drives the UI**: the toolbar toggle, the dimmed look, the dot, the checkbox and the status-bar notes were
  checked by type check and the pure-module tests only.
- **Open file** (`open_file`) ignores Show hidden: an explicit target is always opened.

## Find duplicates

- **Not byte-identical checked.** A duplicate is the same multiset of `(size, CRC32)` of the direct members, so member
  paths are ignored by design: two archives with the same files in different folders match, and a CRC32 collision
  (unlikely with the size alongside) would too. The result shows the member count and total size, not a comparison.
- **Archives that can't be compared are silent:** empty archives, archives of zero-byte files and archives with a
  non-empty member that has no CRC (some 7z) never show as duplicates, and nothing says they were left out.
- **A set's size is the total of its members**, not the size of the archive files (which differ for re-packed copies).
- **The first run reads every entry** (one query over `entries`, grouped in memory) while holding the DB connection, so
  other commands wait for it on a very large index. Later runs use the cache until the next index run.
- **Case-variant folders** that merge into one Files node keep the first node key, so an archive that only exists
  under the other spelling is not matched to its node.
- **No test drives the UI**: the button, `DupeBar`, `DupeTiles` and the result headers were checked by type check, a
  production build and the pure-module tests only.

## Folder info box

- **It walks the subtree on every first hover** (a whole library at the root volume), with one `Inherited` push per
  folder. The answer is cached in the UI, but not in the backend, and an index run or tag edit clears it.
- **A file without an indexed size adds nothing** to the size, with no hint in the box.
- **Mouse only:** the box opens on pointer rest, not on keyboard focus.
- **It stays where the pointer first rested** while the pointer moves inside the same tile.
- **A failed or vanished folder shows only its paths**, with no error text.
- **No test drives the UI:** the rest delay, closing, placement and the box itself were checked by type check, a
  production build and the pure-module tests (`info.ts`, `infocache.ts`) only. `infohover.ts` (DOM events) has no test.

## Ideas not built yet

- A tag manager: rename, merge or delete a tag everywhere.
- Filters other than `tag:`, `supported:` and `hidden:` terms (such as "has no picture"), and negation (`-tag:x`).
- Catalog id as a tag.
- Searching file contents or readmes, saved searches, and search history.
- Showing the original case on tiles (they show the lowercase name; the case appears only in search).
- Bulk Open, Rescan or Use as folder thumbnail for a selection.
