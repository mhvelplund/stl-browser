# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

Desktop app for Windows and macOS (Rust + Tauri 2, Svelte 5 + TypeScript UI) for browsing 3D-print collections: STL/OBJ/LYS files and
images, often inside RAR/ZIP/7Z archives nested in other archives. Folders are added to a SQLite index, rescanned
incrementally, and browsed Explorer-style.

**Read `docs/index.md` first.** It holds the architecture, the data on disk, the invariants and the testing patterns.
The docs in `docs/` are the authority on how the app works:

- `docs/features.md`: how each feature behaves and why (indexing, the Files view, thumbnails, drag/extract, open, search, tags,
  multi-select).
- `docs/ui.md`: layout, components, input, the pure TS modules, theme tokens, fixed UI text.
- `docs/archive-patterns.md`: layout patterns, the model resolver algorithm, the parity baseline and spot checks.
- `docs/virtual-tree.md`: resolved tables, the Files tree and the internal model tree, naming rules (lowercase, merge, `_1` postfixes, `!` hover
  paths, padlock items), node and tag keys.
- `docs/known-issues.md`: open problems by area, and ideas not built yet.

## Commands

```sh
cargo test --workspace                                   # all Rust tests
cargo test -p stl-scan --test nested                     # one integration test file
cargo test -p stl-index --test db <name_filter>          # one test by name
STL_BROWSER_RAR_FIXTURE=<some.rar> cargo test -p stl-scan --test rar -- --ignored   # RAR test, needs a real file
STL_BROWSER_DRAG_CHECK="<folder>|<name>" cargo test -p app --lib drag_real -- --ignored   # real-data drop; needs an indexed STL_BROWSER_HOME
cargo run --release -p stl-index --bin stlx -- add <dir> | index | extract <entry_id> <out>   # dev CLI
cargo run --release -p stl-index --bin stlx -- tree [<path>] [--depth N] [--real]  # print the Files tree
cargo run --release -p stl-index --bin stlx -- parity <other.db>       # compare resolved tables with another index (+ spot-checks.json in the app dir)
npm --prefix app run tauri dev                           # launch the app
npm --prefix app run build:exe                           # release exe only -> target/release/stl-browser-<version>.exe
npm --prefix app run build:installer                     # NSIS installer -> target/release/bundle/nsis/
# on macOS both build universal: binary stl-browser-<version>-macos and the DMG under target/universal-apple-darwin/release/
# (needs: rustup target add aarch64-apple-darwin x86_64-apple-darwin)
npm --prefix app run check                               # svelte-check (UI type check)
npm --prefix app test                                    # UI logic tests (node --test on src/lib/*.test.ts)
```

Set `STL_BROWSER_HOME=<scratch dir>` for `stlx` and test runs so they don't touch the real `~/.stl-browser/`.

## Architecture

Cargo workspace (`crates/*` + `app/src-tauri`), layered so I/O stays out of the core:

- `crates/stl-core`: pure logic, no I/O. `names.rs` (file kinds, name heuristics); `resolve/` (the model resolver, a
  faithful port of the prototype: physical/logical trees, model detection, asset attachment, unit collapse; it only
  feeds the generated tags now); `vtree/` (the tree type, naming rules and hover paths, `files.rs` (the Files tree the
  app shows) and `models.rs` (the internal model tree behind the generated tags) builders fed by row structs,
  `search.rs`, `filter.rs` with the shown file endings, and `tags.rs` with tag kinds, query parsing, effective tags and
  tag matching).
- `crates/stl-scan`: archive access. `archive.rs` puts ZIP/7Z/RAR behind one `Archive` trait (`open`); `nested.rs` lists
  archives recursively (max 3 deep, >256 MiB or anything nested in a RAR spills to a temp file); `extract.rs` re-opens a
  file by its `chain` of archive members; `discover.rs` walks a root and emits one source per archive plus one per
  top-level folder with loose files; `extract_many_entries` reads many files from one archive in a single pass.
- `crates/stl-thumb`: thumbnails. `cache.rs` (cache names), `image.rs` (scale within 256×256 + JPEG q80), `mesh.rs` (STL/OBJ),
  `preview.rs` (the pictures embedded in 3MF and LYS files; a 3MF's carousel), `raster.rs` (CPU z-buffer renderer and the 12-frame
  turntable strip shown on hover), `generate.rs` (one archive pass per batch), `queue.rs` (two-level priority queue
  with replace semantics). Render one file by hand: `cargo run --release -p stl-thumb --example thumb -- [--spin|--all] <in> <out.jpg>`.
- `crates/stl-drag`: drag-out of files written on request. `Descriptor.rel` is always `/`-separated.
  - `promise.rs` (all OSes, unit-tested): groups the drag into top-level items and writes one into a folder (`.part`
    then rename, never overwriting); backs the macOS drag.
  - `windows/`: OLE. `data.rs` is the `IDataObject` (file descriptors, contents written on request, async copy),
    `stream.rs` an `IStream` over a delete-on-close temp file, `source.rs` the drop source. `prepare` creates the
    object in the MTA; `run_drag` runs `DoDragDrop` on the STA with a marshaled proxy, so Explorer's calls never block
    the UI thread. `tests/drop.rs` drops on the shell's own drop target for a temp folder, so no mouse is needed.
  - `macos.rs`: one `NSFilePromiseProvider` per top-level item; Finder calls the delegate on a background
    `NSOperationQueue`. Needs a real Mac and mouse to test.
- `crates/stl-index`: `~/.stl-browser/index.db` (SQLite, WAL). `config.rs` reads `~/.stl-browser/config.yaml`
  (`shown_extensions`, `check_for_updates`, once at startup); `db.rs` holds schema + migrations; `scanstore.rs` holds
  `add_root` / `scan_root` (incremental rescan by size, mtime and folder file-name fingerprint; errored sources retried;
  vanished sources deleted; a root inside another root is skipped); `resolvestore.rs` holds `index_all` (scan, then
  re-resolve changed collections per (root, collection)); `views.rs` loads rows and builds the Files tree and the
  internal model tree (inner roots become alias volumes; heroes and posters get their entry); `thumbstore.rs` sorts thumbnail requests into ready,
  failed and jobs; `tagstore.rs` reads and writes user tags and hides (keyed by real path); `export.rs` locates an export plan's files and writes them to a folder (Extract to…); `parity.rs` backs `stlx parity`. `bin/stlx.rs` is the dev CLI.
- `app/src-tauri`: Tauri shell (`lib.rs` setup and the `thumb` protocol, `state.rs` with the cached Files tree, the
  index busy flag and the thumbnail service, `commands.rs`, `browse.rs` for `list_folder` and carousel slots,
  `indexer.rs` for background index runs, `thumbs.rs` for thumbnail requests, workers and `thumb-ready`, `export.rs` for `begin_drag` and `extract_to`,
  `update.rs` for the startup update check against GitHub releases and Update now; the fetch is injected so tests never hit the network).
  `app/src/routes/+page.svelte` plus `app/src/lib/` (components, and pure `grid`/`nav`/`items`/`indexrun`/`carousel`/`selection`/`band`
  modules with tests):
  SvelteKit UI with the static adapter.
- The resolver is a port of an earlier Python prototype (still in git history). Its tests live on as
  `crates/stl-core/tests/{names,resolve,vtree_models}.rs`; the fidelity rules are in `docs/archive-patterns.md`.

DB tables split into **cached listings** (`roots`, `sources`, `entries`; rebuildable) and **user data** (`settings`,
`selected_thumb`, `tags`, `node_tags`; never rebuilt, keyed by stable path strings, never row ids). Resolved tables
(`groups`, `models`, `model_files`, `assets`) are rebuilt per collection and must never hold user data. `thumbs` is
bookkeeping for the regenerable `~/.stl-browser/thumbs/` cache; its rows cascade with their entries.

## Rules and gotchas

- **Schema changes go through `MIGRATIONS` in `crates/stl-index/src/db.rs`**: append a step, bump `SCHEMA_VERSION`,
  update `crates/stl-index/tests/db.rs`.
- **Commitizen owns the version.** Every push to `main` bumps it from the conventional commits, updates `CHANGELOG.md`
  and publishes a release (`.github/workflows/release.yml`, `.cz.toml`). Don't bump versions or edit `CHANGELOG.md` by
  hand, keep commit messages conventional, and don't pin a `version` on internal path dependencies.
  `uvx --from commitizen cz bump --dry-run` shows the next bump. Releases build on Windows and macOS runners;
  `.github/workflows/ci.yml` runs the tests on both for every pull request, so macOS-only breakage shows up there.
- **Platform-specific code goes behind `cfg`**: `cfg(windows)` / `cfg(target_os = "macos")`, with a fallback for other
  targets (see `export.rs` `mark_downloaded`, `start_drag`; `thumbs.rs` `thumb_url`).
- **Commit types: only `feat!`, `feat`, `fix` and `chore`.** Anything that shouldn't change the version is a `chore`
  with a scope, e.g. `chore(docs): ...` for documentation, `chore(ci): ...` for the pipeline. No `docs:`, `ci:`,
  `refactor:`, `test:` etc.
- **Release profile uses `panic = "unwind"` on purpose** so archive-parser panics become source errors. Don't switch to
  `abort`.
- **Password-protected archives are never opened or decrypted**: detect from headers, store `locked = 1` with no
  entries.
- **`unrar_sys` doesn't link `advapi32`**; `crates/stl-scan/src/lib.rs` links it explicitly.
- **unrar can't write to a still-open file**: close the handle first (`NamedTempFile::into_temp_path`), or nested
  archives inside RARs silently fail.
- **No RAR fixtures** (can't create RARs without WinRAR). Verify RAR paths against a real collection with a RAR
  holding many nested zips. Where that data lives on this machine goes in the git-ignored `CLAUDE.local.md`.
- **No real names in the repo.** Tests and docs use invented collection, studio and model names; keep it that way
  (no franchise, studio or product names, no machine-specific paths).
- **Leave `.3d-model-library\` folders alone**: they belong to another tool. Discovery skips dot-folders.
- **Shell heredocs here mangle backslashes.** Write source files with the editor tools.
- **Don't kill processes by image name** (e.g. `taskkill /IM node.exe`); find a dev server by its port.

## Workflow

**Never commit directly to `main`** unless explicitly asked. To start a new feature, branch from a fresh `main`:
`git checkout main && git pull` first, then `git checkout -b <feature-branch>`. Land work through a pull request.

Features are designed and planned with `superpowers:brainstorming` / `superpowers:writing-plans`. Specs and plans go in
the git-ignored `.superpowers/specs/` and `.superpowers/plans/`, never in `docs/`. Plans are executed inline with TDD
per step, a ledger in `.superpowers/sdd/<plan>/`, and one fresh reviewer at the end. When a feature lands, fold its
durable rules and decisions into `docs/` (`features.md`, `ui.md`, `index.md`, deferred review items in
`known-issues.md`); the docs describe the app as it is now, not its history.
