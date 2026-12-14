# The UI

The Svelte 5 + TypeScript UI is a SvelteKit app built with the static adapter. It is one page,
`app/src/routes/+page.svelte`, plus components and pure logic modules in `app/src/lib/`. Behaviour rules that are not
only UI are in [`features.md`](features.md). The clickable mockup the layout follows is
<https://claude.ai/artifact/Vum7b4yY5TjCBW1Csez2BH>.

## Layout

- **Window title**: `STL Browser <version>` (e.g. `STL Browser 1.6.0`), set at startup from the build's version
  (`commands::window_title()`). It is what the Windows taskbar shows (hover tooltip and preview, and the button label
  when buttons aren't combined) and what the macOS Window menu and Mission Control show. Until setup runs, the window
  has `tauri.conf.json`'s plain `STL Browser`; the page's own `<title>` (`app.html`) is also `STL Browser`.
- **Toolbar** (`Toolbar.svelte`): Back, Up, breadcrumbs (starting at "Library"), and icon buttons. The app shows the
  Files view only, so there is no view toggle.
  - **Show hidden** is an eye, the first icon button after the breadcrumbs (before Search), `aria-pressed` while hidden items are shown (a
    struck-through eye while they are left out). Its hover text is "Show hidden items" / "Hide hidden items". It is off by
    default and remembered; see [Hidden items](features.md#hidden-items).
  - **Search** is a magnifying glass, `aria-pressed` while the bar is open.
  - **Find duplicates** (two overlapping squares) follows Search, `aria-pressed` while duplicate results are shown. Its
    hover text is "Find duplicate archives in this folder"; see [Find duplicates](features.md#find-duplicates).
  - **Tags** shows or hides the tag panel.
  - **Rescan** is the 🗘 glyph (U+1F5D8, in "Segoe UI Symbol"). Its label is "Rescan folder" inside a folder and
    "Rescan all" at Library.
  - **Add folder** opens the dialog plugin's folder picker.
  - Add and Rescan are disabled while an index run is busy.
- **Search bar** (`SearchBar.svelte`), under the toolbar while search is open:
  - the field, focused when the bar opens, with the placeholder "Search names, tag:name, supported:yes";
  - Free / Word / Regexp as a segmented control;
  - Aa (match case);
  - the scope ("in Library", "in coll › orc");
  - an error slot (bad regexp) and the truncation note;
  - the list/tile toggle;
  - the `tag:`, `supported:` and `hidden:` completion list (the flag terms offer `yes` and `no`).

  Esc closes it, and clicking the glass again closes it too.
- **Duplicates bar** (`DupeBar.svelte`), instead of the search bar while duplicates are shown: the label "Duplicate
  archives", the scope, the truncation note, the list/tile toggle and a close button. The results are `DupeTiles.svelte`
  (tiles, one section per set under a header such as `3 copies · 1.5 MB`; not virtualized, the rubber band and the
  visible range come from the DOM) or `ResultList` with its `headers` prop (header rows before each set).
- **Title row:** the folder name (or "Library") and `folderSummary` counts.
- **Main area:** a virtualized `TileGrid`, or in search the result grid or the compact `ResultList`. Beside it is the
  `<aside>` tag panel (`TagPanel.svelte`, about 260 px). The grid reflows by itself because it binds `clientWidth`.
- **Empty states:** with no roots, "No folders yet" with an Add folder button. An empty folder shows "This folder is
  empty". A search with no hits shows "No matches"; duplicates with none show "No duplicates" ("Looking for duplicates…" while they load).
- **Status bar** (`StatusBar.svelte`):
  - left: "<n> folders indexed · <models> models · <files> files", with a warning when a root is missing (the paths are
    in its `title`);
  - middle: a hint, which is the selected item's real paths (`|`-joined), `N selected`, the last result (index, extract,
    open), or usage help;
  - right: index or extract progress (`Indexing k / n`, a bar, the source name, and a Stop × button), and
    "Thumbnails: n queued" / "Thumbnails up to date".

  Results stay until the next selection.
- **Context menu** (`ContextMenu.svelte`), on a tile or a hit:
  - **Open**, **Extract to…**, **Reveal in Explorer** (Finder on macOS, File System elsewhere; also on locked items),
    **Rescan** (folders), and **Use as folder thumbnail** (image or mesh files, in listings
    only), then **Hide** or **Unhide** (the selection, or the right-clicked item; "Unhide" when every item is hidden
    itself, through `edit_tags` with kind `hidden`);
  - then **Delete** (tiles and hits, locked items included), left out while an index run or an extraction is busy;
  - with several items selected, only Extract to…, Hide / Unhide and **Delete N items**.

  Escape, a click outside or scrolling closes it. The WebView's own menu is suppressed on tiles only.
- **Delete dialog** (`DeleteDialog.svelte`), the one confirmation of a delete (see [Delete](features.md#delete)): a
  modal `<dialog>` like the update dialog, headed "Delete <name>?" or "Delete N items?", then `N items · <size>`, up to
  10 items, each its name over its real paths (monospace, `--muted`), then "and N more". In `--warn`: one line per
  merged folder ("<name> stands for N folders on disk; all of them are deleted") and "This archive will be rewritten
  without them:" / "These N archives will be rewritten without them:" over the list of archives. Then where things go
  ("They go to the Recycle Bin. A rewritten archive's old copy goes there too.", Trash on macOS, "They are deleted for
  good." elsewhere). Buttons **Cancel** (focused) and **Delete** (`--error` text and border). Escape is Cancel, Enter
  presses the focused button. Keys don't reach the page while it is open.
- **Update dialog** (`UpdateDialog.svelte`), when the startup check finds a newer release (see
  [Update check](features.md#update-check)): a modal `<dialog>` (`showModal`, a dimmed backdrop, `--bar` background,
  `--line` border) headed "Version X.Y.Z is available (you have A.B.C)". Below it, a scrolling list with one section per
  newer release ("Version X.Y.Z"), each with its note headings in plain words (`Feat` → "New", `Fix` → "Fixed",
  `BREAKING CHANGE` → "Breaking changes", others as they are) over bullet lists; a scope is bold before the text, and a
  release without notes says "No release notes". Buttons, right-aligned: **Not now**, **Skip this version**, and
  **Update now** in the accent colour. While Update now downloads, Not now reads **Cancel** (Skip this version and
  Update now are disabled) and the line above the buttons shows "Downloading… 1.5 of 12.0 MB"; Cancel or Escape stops
  the download and closes the dialog with no note. Errors show there in `--error`. Escape is Not now otherwise. Keys don't reach the page's shortcuts while it is open.

## Tiles

- **`TileGrid`:** tiles at least 200 px wide with an 8 px gap and 20 px padding. Rows are `tile + 56 (TEXT) + gap`
  high. Only the visible rows (plus overscan) are rendered (`grid.ts`). It restores the scroll offset on Back and
  reports the visible index range for thumbnail requests. Revealing a tile re-applies when the layout settles (a
  scrollbar appearing drops a column) until the user scrolls.
- **`Tile`:**
  - a button with `title` = the real paths, one per line, for files and padlock items; a folder-like item has no `title`
    and opens the info box instead (`InfoBox`, below);
  - square art (`TileArt`), a badge top-left (the archive format), the name (ellipsis) and `subtitle()`;
  - with more than one carousel slot: ‹ › buttons on hover/focus and a `k / n` chip. The arrows don't select or open the
    tile;
  - a **hidden item** (`item.hide` set, listed because Show hidden is on or found by `hidden:`) is dimmed to 45 %
    opacity (the tile's button, or the result row) and carries the hidden dot.
- **`InfoBox`:** the folder info box (see [Folder info box](features.md#folder-info-box)), mounted once in
  `+page.svelte`. A `position: fixed` popover like the `TagDots` one (`--bar` background, `--ctl-line` border, tokens
  only, `pointer-events: none`): the real paths, a `--line` rule, the summary, another rule and the tag rows in a
  two-column grid (a dot in `--tag-<kind>` / `--tag-hidden`, the name, `× n`), then `+k more`. Tiles (`Tile`, also in
  `DupeTiles`) and result rows (`ResultList`) ask for it with the `infoHover` action (`infohover.ts`, which holds the
  rest timer and the close events and tells the one box what to show); the page gives them Show hidden and the
  listing path as Svelte context (`INFO_CONTEXT`), and a hit brings its own `parent`. The box is placed hidden, measured,
  then shown (`place`), so it doesn't flash at the corner. Answers come through `api.infoCache`.
- **`TileArt`:** a composite is a CSS 2×2 grid, and a pic (or a file's own `sub` picture) is one `<img>`
  (`object-fit: contain`, `draggable="false"`). An id with no url yet shows a pulsing skeleton. A `null` url, or no
  slot, shows `KindIcon`. While the pointer rests on a tile showing a mesh still (`hover` from `Tile`), the turntable
  strip plays over it (`spin.ts`).
- **`KindIcon`:** inline stroke SVGs: folder, volume, archive (box), mesh, image, other file, and a **box with a
  padlock** for locked archives. Locked tiles are
  tinted and never open.
- **`TagDots`:** 8 px dots, one per tag kind, in the lower-right of the art (so the row height doesn't change), and at
  the end of a result row. Props: `tags` (own, solid dots), `inherited` (from folders above) and `inline`. A kind only a
  folder above has gets a **dotted dot**: a 1 px dotted ring in the kind's colour round a faint (30 %) fill, still 8 px;
  an item with a tag of the kind shows the solid dot. Hovering shows a popover of `TagPill`s grouped by kind, then the
  inherited pills in groups labelled "<Kind> · from above". A user-set pill of a generated kind has a ✎ mark. The
  yellow dot and pill are labelled "Supported". The accessible label lists own tags, then inherited ones marked
  "(from a folder above)". **The hidden dot** is a blue-grey dot (`--tag-hidden`) after the tag dots, fed from the
  `hiding` prop (`Item.hide`), not from `tags`: solid when the item is hidden itself, dotted when hidden through a
  folder above. Its popover entry reads "Hidden" / "Hidden · from above", and the label "Hidden" / "Hidden (from a
  folder above)".
- **`TagPill` `inherited`:** a dotted outline in the kind's colour with no fill; used in the dots popover only.
- **`TagPanel` Supported toggle:** a checkbox above the tags, not a pill and not in the tag-kind menu. For one item it
  is checked when the item's own tags have the flag; unchecked with "via `<folder>`" when only a folder above has it
  (toggling still edits the item itself). Over a selection it is checked when all editable items have it,
  indeterminate when some do, and a click sets it on for all unless it is on for all. Disabled for an item that shares
  a folder with its owner. The flag is left out of the pill and "Removed tags" lists.
- **`TagPanel` Hidden checkbox:** below Supported, labelled "Hidden", for the flag of *hidden items* (not hidden tags).
  For one item it is checked when the item is hidden itself, and unchecked with "via `<folder>`" when only a folder
  above hides it. Over a selection it is checked when all editable items are hidden themselves, indeterminate when
  some are, and a click hides all unless all are hidden (`hideState`, `flagOp`). The section that lists the
  generated tags the user removed is headed "Removed tags", with a Restore button each.

## Input

- Click, Ctrl-click, Shift-click and the rubber band select (see [Multi-select](features.md#multi-select)).
- Double-click or Enter opens a folder. Double-clicking a file opens it in its Windows app.
- Backspace or Alt+Up goes up. Alt+Left goes back (Back restores the scroll position). The mouse Back button (button 3)
  goes up: `mousedown` and `mouseup` are prevented so the WebView doesn't navigate. Button 4 is left alone.
- Ctrl+A selects all shown items. Esc closes the menu, then the completion list, then search, then clears the
  selection (and a second Esc closes the duplicates).
- Del (or Cmd+Backspace, for macOS keyboards without a Del key) deletes the selection, in listings and results,
  after the confirmation. Del with a modifier does nothing.
- Global keys are ignored while focus is in an input.
- A drag starts after 6 px with the primary button held (`dragstart.ts`).

## Pure modules (tested with `node --test`)

| Module | What it holds |
|---|---|
| `api.ts` | Types mirroring the Rust DTOs (camelCase) and `invoke`/`listen` wrappers |
| `grid.ts` | Column count, tile width, visible rows |
| `nav.ts` | Immutable navigation history: `open`, `goTo`, `up`, `goBack`, `settle` (follow a fallback path), `crumbs` |
| `items.ts` | Tile subtitles and the title-row summary (singular/plural) |
| `indexrun.ts`, `extractrun.ts` | Status-bar text for finished index and extract runs ("Stopped after N of M", and the hidden files an extraction left out) |
| `carousel.ts` | Slots from an item (and a file's own extra pictures), stepping, slot keys, and high/low thumbnail requests from the visible range |
| `spin.ts` | The turntable strip's url for a mesh still, frame count and hover delay |
| `dragstart.ts` | The 6 px drag threshold |
| `info.ts` | Folder info box text and layout: `formatMB`, `summary`, `tagRows` (kind / count / name order, 8-row cap, `moreLabel`), `rowLabel`, the 500 ms `REST_MS` and `movedAway` jitter test, `place` (box position and flipping) |
| `infocache.ts` | The `folder_info` answers per (path, name, Show hidden), `invalidate()`, and dropping answers that were in flight at an invalidation |
| `search.ts` | Highlight runs from char marks (`Array.from`), the relative "where" path, the scope label |
| `dupes.ts` | Duplicate results: set headers (`N copies · size`), human sizes, flattening sets to hits, the truncation note |
| `tags.ts` | Kind order and labels, dot kinds (`dotKinds(own, inherited, hide)`: one `{ kind, inherited }` per kind, solid wins, a last hidden dot) and the dots label, grouping, `removalAction`, `mergeTags` for a selection, the Supported toggle (`supportedState`, `flagOp`), the Hidden checkbox and menu (`hideState`, `hideFrom`, `hideEntry`) |
| `tagcomplete.ts` | `tag:`, `supported:` and `hidden:` completion: the term under the caret, matching names or `yes`/`no`, replacement |
| `delete.ts` | Delete targets (locked items too), the menu label (`Delete` / `Delete N items`), `isDeleteKey`, the confirmation's text (heading, summary, 10 rows and "and N more", the archives line, merged and bin notes) and the result line |
| `dragrun.ts` | The status-bar line for a drag that left items out (locked or too long, and hidden files) |
| `update.ts` | The update dialog's headline, note headings in plain words (`sectionTitle`), the download line (`progressText`), and `UPDATE_CHECK_DELAY` |
| `selection.ts`, `band.ts`, `bandgesture.ts` | Selection model, rubber-band geometry, the band gesture with auto-scroll |

Keep logic out of the `.svelte` files where it can be tested here. Tests import with a `.ts` extension
(`allowImportingTsExtensions`) and use no test framework.

## Theme (`theme.css`)

Colours are CSS custom properties on `:root`, with a light override under `@media (prefers-color-scheme: light)`. The
scheme follows the OS.

| Token | Dark | Light |
|---|---|---|
| `--bg` | `#15171a` | `#f6f7f9` |
| `--bar` | `#1b1e22` | `#ffffff` |
| `--line` | `#2c3137` | `#dde1e6` |
| `--ctl` / `--ctl-line` | `#22262b` / `#343a42` | `#eef0f3` / `#cdd2d9` |
| `--text` / `--muted` | `#e8eaed` / `#9aa1ab` | `#1b1e22` / `#5b636d` |
| `--accent` / `--on-accent` | `#5cc8d6` / `#0e2226` | `#0e7c8a` / `#ffffff` |
| `--sel-bg` / `--sel-line` | `#1c2a2d` / `#3e8f99` | `#e1f3f5` / `#0e7c8a` |

There are more tokens (`--ctl-hover`, `--text-strong`, `--faint`, `--accent-hover`, `--tile-hover`, `--art`,
`--art-ink`, `--chip`, `--chip-text`, `--warn`, `--error`) in the file. Each tag kind has `--tag-<kind>` and
`--tag-<kind>-text` in both schemes: user green, support yellow, creator red, edition purple, and `--tag-hidden` for the
hidden dot (dark `#8fa3bf`, light `#5b6b82`, text `#0f1a2b` / `#ffffff`), a neutral blue-grey. Use tokens,
never literal colours, and check contrast in both schemes. Focus rings are `2px solid var(--accent)`.

**Fonts:** `"IBM Plex Sans", "Segoe UI", system-ui, sans-serif` (and Plex Mono / Cascadia Mono). They are local; the
UI fetches nothing (no web fonts, no CDN). The only network calls are the backend's update check and installer download.

## Remembered in `localStorage`

Wrap every access in try/catch.

- `results-as-list`: search and duplicate results as the compact list instead of tiles.
- `tagPanel`: the tag panel is open.
- `showHidden`: Show hidden is on (hidden items are listed, dimmed). Off when absent.

The search bar's mode, case and open state are not remembered.

## Fixed UI text

Some strings are pinned by tests or by the design, so change them with care:

- the window title `STL Browser <version>`;
- the panel title `N items`, the checkbox "Hidden" (hidden items) and the section heading "Removed tags" (hidden tags);
- the Show hidden hover texts "Show hidden items" / "Hide hidden items", and the notes "N hidden files left out of the
  drag (Show hidden is off)" and "· N hidden files left out (Show hidden is off)" after an extraction;
- the info box: `N files · X.X MB` (`1 file`, `0 files · 0 MB`, `< 0.1 MB`), `…` while loading, the rows `Supported` and
  `Hidden`, `× n`, and `+k more`;
- the faded pill tooltip `k of N`;
- the skip hint `N items share a folder with another item and are skipped`;
- the footer `N selected`;
- the picker title `Extract N items to`;
- `showing first 1000`;
- `No duplicates`, `Looking for duplicates…` and `N copies · <size>`;
- the delete dialog: "Delete <name>?" / "Delete N items?", `N items · <size>`, "and N more", "This archive will be
  rewritten without them:" / "These N archives will be rewritten without them:", "<name> stands for N folders on
  disk; all of them are deleted", "They go to the <bin>. A rewritten archive's old copy goes there too." / "They are
  deleted for good.", the buttons "Cancel" and "Delete", the menu entries "Delete" / "Delete N items", and the status
  lines "Deleted N items", "Deleted k of n · <error>" and "Could not delete: <error>";
- the update dialog: "Version X.Y.Z is available (you have A.B.C)", "Version X.Y.Z", "New" / "Fixed" / "Breaking
  changes", "No release notes", the buttons "Not now" ("Cancel" while downloading), "Skip this version" and "Update
  now", "Downloading…" (with `X.X MB` or `X.X of Y.Y MB`), and the status-bar notes "Version X.Y.Z skipped" and
  "Opened the release page of version X.Y.Z".
