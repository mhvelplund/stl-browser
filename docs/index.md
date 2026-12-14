# STL Browser: developer guide

A desktop app for Windows and macOS (Rust + Tauri 2, Svelte 5 + TypeScript UI) for browsing 3D-print collections:
folders of STL/OBJ/LYS files and images, often inside RAR/ZIP/7Z archives nested inside other archives. You add folders
to an index and browse them like a file manager with very large icons, in the *Files* view: the real disk and archive
layout, where archives open like folders. A model resolver works out models, variants and creators behind the scenes;
the app uses it only for the generated tags (the Supported flag, creator and edition).

Each folder shows a carousel of the pictures inside it. Items can be tagged and searched, and anything can be dragged
out to Explorer or Finder to extract it.

## Where to read what

| Doc | Content |
|---|---|
| This page | Architecture, data on disk, invariants, testing, working notes |
| [`features.md`](features.md) | How every feature behaves and why: indexing, the Files view, thumbnails, drag/extract, open, search, tags, multi-select |
| [`ui.md`](ui.md) | Layout, components, input, the pure TS modules, theme tokens, fixed UI text |
| [`virtual-tree.md`](virtual-tree.md) | Resolved tables, the Files tree and the internal model tree, naming rules, hover paths, node and tag keys |
| [`archive-patterns.md`](archive-patterns.md) | Collection layout patterns, the model resolver algorithm (the source of generated tags), the parity baseline |
| [`known-issues.md`](known-issues.md) | Open problems by area, and ideas not built yet |

UI mockup (clickable): <https://claude.ai/artifact/Vum7b4yY5TjCBW1Csez2BH>

When a feature lands, update these docs, not a plan: behaviour in `features.md`/`ui.md`, deferred items in
`known-issues.md`, structure here.

## Architecture

The repo is a Cargo workspace (`crates/*` + `app/src-tauri`), layered so I/O stays out of the core:

```text
crates/stl-core/    pure logic, no I/O
  names.rs            file kinds and name heuristics (variants, parts, image roles, parse_name, volume_name)
  resolve/            the model resolver: physical/logical trees, model detection, asset attachment, unit collapse
                      (feeds the generated tags only)
  vtree/              the tree type, naming rules and hover paths (mod.rs), files.rs (the Files tree) and models.rs
                      (the internal model tree behind the generated tags), search.rs, dupes.rs (duplicate archives),
                      filter.rs (shown endings), tags.rs, hide.rs (hidden items), export.rs (export plans),
                      info.rs (folder info box: mesh files, size, tag counts)
crates/stl-scan/    archive access: archive.rs (ZIP/7Z/RAR behind one `Archive` trait), nested.rs, extract.rs,
                    session.rs (ExtractSession), discover.rs, rewrite.rs (remove members from ZIP/7Z, nested too;
                    `replace_archive` swaps in a verified copy)
crates/stl-thumb/   cache.rs, image.rs, mesh.rs (STL/OBJ), preview.rs (3MF/LYS pictures), raster.rs (CPU renderer and
                    turntable strip), generate.rs, queue.rs
crates/stl-drag/    lib.rs (Descriptor, Contents), promise.rs (top-level items, writing one into a folder; all OSes);
                    windows/ (data.rs IDataObject, stream.rs, source.rs; `prepare` MTA, `run_drag` STA);
                    macos.rs (NSFilePromiseProvider per top-level item, delegate on a background queue)
crates/stl-index/   paths, db.rs (schema + migrations), config.rs, scanstore.rs, resolvestore.rs, views.rs,
                    thumbstore.rs, tagstore.rs, export.rs, dupes.rs (archives and their members' sizes and CRCs), parity.rs; bin/stlx.rs (dev CLI)
app/src-tauri/      Tauri shell: lib.rs (setup, `thumb` protocol), state.rs (DB, cached Files tree, duplicate groups, busy flags, thumbnail
                    service), commands.rs, browse.rs (listings, carousels, search, tags, `folder_info`), indexer.rs, thumbs.rs,
                    export.rs (begin_drag, extract_to, open_file), reveal.rs, delete.rs (delete_plan, delete_items,
                    the recycle bin per OS), update.rs (startup update check: release parsing,
                    notes, installer download)
app/src/            SvelteKit UI (static adapter): routes/+page.svelte, components and pure modules in lib/ (see ui.md)
```

- **Native archive crates** (`zip`, `sevenz-rust2`, `unrar`), with no 7-Zip or other external tool at runtime.
  `unrar_sys` doesn't link `advapi32`, so `stl-scan/src/lib.rs` links it explicitly.
- **Commands** follow the `*_impl(state, …)` pattern: the `#[tauri::command]` wrapper calls a plain function that
  tests can call on an `AppState`. Slow commands are `#[tauri::command(async)]`. DTOs are serde `camelCase`, and the
  same shapes are mirrored in `app/src/lib/api.ts`.
- **Events:** `index-progress`, `index-done`, `thumb-ready`, `extract-progress`, `extract-done`, `update-progress`.
  Delete (`delete_plan`, `delete_items`) has none of its own: the scoped rescan after it reports through
  `index-progress` and `index-done`.
- **The tree cache:** the Files tree, its per-node counts and the generated tag names (`browse::Views`) are built once
  (on first use) into `AppState` and swapped in by the index worker after each run. `build_views` also builds the
  resolver's model tree, but only to copy its generated tags onto the Files tree (`copy_tags`); it isn't kept. The counts
  with hidden items left out are cached in `AppState::hide`, tagged with the tree and the hidden keys' fingerprint. Per-call user data (`selected_thumb`, tags, hidden items, hidden tags) is read from the
  DB on each command, so edits need no rebuild.
  The duplicate groups (`AppState::dupes`, read from `entries` on the first Find duplicates) are cached the same way,
  for the tree they were built from.

## Data on disk: `~/.stl-browser/`

`STL_BROWSER_HOME` points everything elsewhere (tests, `stlx`, scratch runs).

- **`index.db`** (SQLite, WAL, `foreign_keys = ON`, 5 s busy timeout), schema version 8:
  - **Cached listings, rebuildable:** `roots` (added folders), `sources` (one per archive or folder of loose files, with
    `size`, `mtime`, a file-name fingerprint, `locked`, `error`), `entries` (every file, with `path`, `chain`, `size`,
    `crc`, `locked`).
  - **Resolved tables, rebuilt per (root, collection):** `groups`, `models`, `model_files`, `assets`, plus `resolved`
    (collections that are up to date). They never hold user data, and they feed only the generated tags.
  - **User data, never rebuilt:** `settings`, `selected_thumb`, `tags`, `node_tags`, `hidden_tags`. `node_tags` also
    holds the Hidden flag of *hidden items* (tag kind `hidden`); `hidden_tags` holds *hidden tags*, the generated tags
    the user removed. Keyed by stable
    path strings, never by row ids (ids change on every re-index). Rows for vanished paths are kept.
  - **Thumbnail bookkeeping:** `thumbs(entry_id, cache_rel, status, error)`, cascading with its entry.
- **`thumbs/<location>/<content>.jpg`**: the regenerable thumbnail cache (see [`features.md`](features.md#thumbnails-and-the-carousel)).
- **`config.yaml`**: `shown_extensions` and `check_for_updates`, read once at startup.
- **Settings keys** (`settings` table): `update.skipped`, the release version the user chose to skip.
- **`spot-checks.json`** (optional): `stlx parity` spot checks, kept out of the repo because they name real data.

**Schema changes** go through `MIGRATIONS` in `crates/stl-index/src/db.rs`: append a step, bump `SCHEMA_VERSION`, and
update `crates/stl-index/tests/db.rs` (and the app's schema-version test).

### Keys

| Key | Used for | Shape |
|---|---|---|
| Node key, Files | `selected_thumb` (carousel choices), Find duplicates | `f:<source path>|<entry path>`; disk folders `f:<folder path>|` |
| Node key, model tree | internal only: leaves carry their `f:` key, which `copy_tags` matches | `m:<collection>/<path>`; variants `<model key>#<variant>`, parts `<parent key>/<part>`, `#images`, `#docs` |
| Tag key | `node_tags` (tags and the Hidden flag), `hidden_tags` | `r:` + real path, lowercased, `/` → `\`, trailing `\` trimmed |

Tag keys use real paths so a tag survives adding an outer root, and an inner-root volume shares the tags of the same
folders in the outer volume. Old `selected_thumb` rows with `m:` keys (from the removed Models view) are kept but not
read.

## Invariants

- **Password-protected archives are never opened or decrypted.** They are detected from headers, stored with
  `locked = 1` and no entries, and shown as one padlock item. They are left out of drags and extractions.
- **No archive may block on a password prompt or crash the app.** The release profile uses `panic = "unwind"` on
  purpose, so a panic inside an archive library becomes an error on that source or file. Don't switch to `abort`.
- **Names shown are lowercase**; real paths keep their case for hovering and extraction. Merge and
  numbering rules are in [`virtual-tree.md`](virtual-tree.md).
- **No entry id is trusted across an index run.** Drags, Extract to…, opening files and Delete are refused while a
  run is busy, and an export locates `(source, chain)` up front.
- **Deleting never loses data silently.** Everything goes to the Recycle Bin / Trash; an archive is changed only by
  swapping in a complete, verified copy after the original went to the bin. Nothing inside a RAR is ever changed.
- **Only one index run and one extraction at a time** (guards on `AppState`).
- **The UI thread never extracts.** Index runs, extraction and thumbnails run on their own threads with their own DB
  connections. Drag data is served from the MTA.
- **The only network calls** are the startup update check against the GitHub releases API (turned off with
  `check_for_updates: false` in `config.yaml`) and the installer download when the user picks Update now. Fonts are
  local and the UI fetches nothing (no CDN). Tests never touch the network: the fetch and download are passed in.
- **Discovery skips dot-folders.** `.3d-model-library\` folders belong to another tool; leave them alone.
- **No real names in the repo.** Tests and docs use invented collection, studio and model names.

## Testing

- `cargo test --workspace`, `npm --prefix app test` (`node --test` on `src/lib/*.test.ts`), and
  `npm --prefix app run check` (svelte-check). All three must pass at every commit.
- **App fixtures:** `app/src-tauri/src/testutil.rs` `library(dir)` writes loose files under `lib/Vol/Coll/`
  (`Orc/orc.stl`, `Orc/orc.jpg`, `Orc/notes.txt`, `Elf/elf.stl`), indexes them and opens an `AppState`. Most
  `browse.rs`, `commands.rs` and `export.rs` tests use it, through `vol/coll/orc` and `vol/coll/elf`.
- **Archive fixtures** are built at test time (`crates/stl-scan/tests/common`: zip, 7z, nested, AES zip). There are no
  RAR fixtures, because RARs can't be made without WinRAR. RAR tests read a real file:
  `STL_BROWSER_RAR_FIXTURE=<file.rar> cargo test -p stl-scan --test rar -- --ignored`. Verify RAR changes against a
  real RAR holding many nested zips.
- **Real-data drag without a mouse:** point `STL_BROWSER_HOME` at an indexed home, set
  `STL_BROWSER_DRAG_CHECK="<folder path>|<name>"` (a folder of the Files view, segments split by `/`), and run
  `cargo test -p app --lib drag_real -- --ignored --nocapture`. It drops the item on the shell's drop target for a temp folder.
- **Resolver regressions:** `stlx parity <other.db>` compares the resolved tables of two indexes per collection, plus
  the spot checks. See [`archive-patterns.md`](archive-patterns.md).
- **Driving the running app:** start it with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`
  and talk CDP to `http://127.0.0.1:9222/json` (`invoke` for commands, the DOM for the UI). Native dialogs, real mouse
  drags and launching Windows apps still need a human.

## Working notes

- Dev CLI: `cargo run --release -p stl-index --bin stlx -- add <dir> | index | tree [<path>] [--depth N] [--real]
  | parity <db> | extract <entry_id> <out>`. `tree` prints the Files tree.
- Two COM gotchas: `FILEDESCRIPTORW` is packed (build one, then copy it in with `write_unaligned`), and
  `CoGetInterfaceAndReleaseStream` releases the stream itself (hold it in `ManuallyDrop`).
- unrar can't write to a temp file that is still open. Close the handle first (`NamedTempFile::into_temp_path`), or
  nested archives inside RARs silently fail.
- **App icons** live in `app/src-tauri/icons` and are generated from one square PNG with
  `npm --prefix app run tauri icon <source.png>`. It writes to the `icons` folder next to `tauri.conf.json` by default;
  the script runs in `app/`, so give the source as an absolute path (a relative one resolves against `app/`). Delete
  the `android/`, `ios/` and `64x64.png` it also writes; only Windows and macOS ship. `app/static/favicon.png` is a
  copy of `128x128.png`.
- Editing `app/src-tauri/Cargo.toml` while `tauri dev` runs starts a rebuild that fails, because `app.exe` is locked.
- Shell heredocs in this environment mangle backslashes, and shell quoting breaks on text with an apostrophe. Write
  source files with an editor.
- **Releases are automatic.** Every push to `main` runs `.github/workflows/release.yml`. Commitizen (`.cz.toml`) picks
  the next version from the conventional commits, writes it to `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`,
  `package.json` and `package-lock.json`, updates `CHANGELOG.md`, and commits and tags as the `commitizen-ci` GitHub App
  (`CZ_APP_CLIENT_ID` variable, `CZ_APP_PRIVATE_KEY` secret). A Windows runner builds the exe and the NSIS installer
  while a macOS runner builds the universal binary and DMG (ad-hoc signed, not notarized). Once both have built, one
  job attaches all four files to the release, so a failed build publishes nothing. Pull requests run
  `.github/workflows/ci.yml`: the Rust and UI tests on both Windows and macOS. A version set by hand that has no tag yet is released as it is. Internal path
  dependencies don't pin a `version`, so a bump doesn't break them.
- **The running version** is `commands::app_version()` in `app/src-tauri` (`CARGO_PKG_VERSION`, the workspace
  version). Commitizen keeps it equal to `tauri.conf.json`'s `version`, and a test in `commands.rs` checks they match;
  never hard-code a version. It is in the window title (`commands::window_title()`), and the UI gets it from the
  `app_version` command (`appVersion()` in `api.ts`) or `AppInfo.version`.
