// Types and calls for the Tauri commands and events (see app/src-tauri/src/{browse,commands,indexer}.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { createInfoCache } from "./infocache";

/** `hidden` is the flag of hidden items: it is edited like a tag but never listed among an item's tags. */
export type TagKind = "user" | "support" | "creator" | "edition" | "hidden";

/** How an item relates to hiding: hidden itself (`own`), hidden through a folder above (`inherited`), or not hidden. */
export type HideState = "own" | "inherited" | null;

/** `byUser`: set (or confirmed) by the user rather than generated. */
export type Tag = { kind: TagKind; name: string; byUser: boolean };

export type Item = {
  name: string;
  kind: string;
  key: string;
  real: string[];
  badge: string | null;
  fileKind: string | null;
  openable: boolean;
  children: number;
  files: number;
  images: number;
  /** The composite's cells; empty when there is no composite slot. */
  composite: Thumb[];
  pics: Thumb[];
  /** The saved (or default) slot in `[composite?, ...pics]`. */
  slot: number;
  /** Set for hidden items, which are listed only with Show hidden on (or as a `hidden:` search hit). */
  hide: HideState;
  /** The item's own tags as visible under its ancestors (a user-set value above masks generated ones of its kind). */
  tags: Tag[];
  /** What it inherits from the folders above, minus what it has itself (same kind and name). */
  inherited: Tag[];
};

export type Thumb = { entryId: number; key: string };

/** `extras`: more pictures of the file after `url`, for its carousel (a 3MF's plates and photos). */
export type ThumbReady = { entryId: number; url: string | null; extras: string[]; pending: number };

export type Listing = {
  path: string[];
  name: string;
  /** The folder's node key: what its saved thumbnail choice is stored under. */
  key: string;
  real: string[];
  files: number;
  images: number;
  items: Item[];
};

export type SearchMode = "free" | "word" | "regexp";

/** A search result: the tile its folder would show, and `parent`, the folder that lists it.
 * `marks` are code-point ranges into `name`. */
export type Hit = Item & {
  parent: string[];
  marks: [number, number][];
};

/** `path` is the scope actually searched (it falls back when a folder vanished). */
export type Found = { path: string[]; hits: Hit[]; truncated: boolean };

/** Copies of one content: `size` is the total size of the members. */
export type DupeSet = { size: number; hits: Hit[] };

/** Duplicate archives below `path` (the scope actually used), largest set first; `truncated`: the limit cut sets off. */
export type Duplicates = { path: string[]; sets: DupeSet[]; truncated: boolean };

export type RootInfo = { id: number; name: string; path: string; missing: boolean };

export type Status = {
  roots: RootInfo[];
  models: number;
  files: number;
  indexing: boolean;
  /** Why `config.yaml` was ignored (the defaults apply), if it was. */
  configWarning: string | null;
};

export type IndexProgress = { index: number; total: number; name: string };

export type IndexDone = {
  ok: boolean;
  error: string | null;
  sources: number;
  listed: number;
  removed: number;
  errors: number;
  locked: number;
  resolved: number;
  models: number;
  warnings: string[];
  seconds: number;
  /** Stopped before every source was looked at. */
  cancelled: boolean;
};

export type ExtractProgress = { index: number; total: number; name: string };

export type ExtractDone = {
  ok: boolean;
  error: string | null;
  files: number;
  dirs: number;
  /** Locked archives left out. */
  skipped: number;
  /** Files of hidden items left out (Show hidden was off). */
  hidden: number;
  /** `[rel, error]` per file that could not be written. */
  failed: [string, string][];
  /** Where the first item went. */
  dest: string;
  seconds: number;
  cancelled: boolean;
};

/** What a drag carries; `skipped` counts locked archives and paths too long for Explorer, `hidden` the
 * files of hidden items left out because Show hidden is off. */
export type DragInfo = { files: number; skipped: number; hidden: number };

/** One item a delete takes, with the real paths deleted for it. */
export type DeleteItem = { name: string; real: string[] };
/** A merged folder that stands for several folders on disk. */
export type Merged = { name: string; folders: number };
/** What the delete confirmation shows. */
export type DeletePlan = {
  items: DeleteItem[];
  /** Bytes: on-disk sizes, and the unpacked size of archive members. */
  size: number;
  /** Every archive that will be rewritten (each level of a nested one). */
  archives: string[];
  merged: Merged[];
  /** "Recycle Bin" or "Trash"; null where things are deleted for good. */
  bin: string | null;
};
/** The result of a delete: real paths `deleted` of `total`, one error per failed path or archive. */
export type DeleteDone = { items: number; deleted: number; total: number; errors: string[] };

/** Hidden items are left out of listings, counts, carousels and searches unless `showHidden`. */
export const listFolder = (path: string[], showHidden: boolean) => invoke<Listing>("list_folder", { path, showHidden });
/** Open a file in its Windows app (extracted to a temp folder first if it is in an archive). */
export const openFile = (path: string[], name: string) => invoke<void>("open_file", { path, name });
/** Open the OS file manager on the folder holding the item, with it selected. */
export const reveal = (path: string[], name: string) => invoke<void>("reveal", { path, name });
/** The Reveal menu entry's text for this OS ("Reveal in Explorer", "… in Finder", "… in File System"). */
export const revealMenuLabel = () => invoke<string>("reveal_menu_label");
/** The folders and files below `path` whose names match `query`. */
export const search = (path: string[], query: string, mode: SearchMode, caseSensitive: boolean, showHidden: boolean) =>
  invoke<Found>("search", { path, query, mode, caseSensitive, showHidden });
/** The archives below `path` that have a copy with the same content, grouped per content. */
export const findDuplicates = (path: string[], showHidden: boolean) => invoke<Duplicates>("find_duplicates", { path, showHidden });
/** One row of a folder's tag section: how many of its mesh files have the tag. */
export type TagCount = { kind: TagKind; name: string; count: number };

/** What a folder holds: its mesh files (what the tile counts), their size in bytes, and the tags on them. */
export type FolderInfo = { files: number; bytes: number; tags: TagCount[] };

/** The folder `name` listed at `path` (`name === ""` is that folder), asked for when the pointer rests on it. */
export const folderInfo = (path: string[], name: string, showHidden: boolean) =>
  invoke<FolderInfo>("folder_info", { path, name, showHidden });
/** `folderInfo` answers kept until an index run or a tag / hide edit; see `infocache.ts`. */
export const infoCache = createInfoCache(folderInfo);
/** A tag or hide edit may change the info boxes: forget their answers once it is done (also when it failed part-way). */
const edited = <T>(p: Promise<T>): Promise<T> => p.finally(() => infoCache.invalidate());

/** Where the app keeps its data, and which build is running. */
export type AppInfo = { appDir: string; dbPath: string; schemaVersion: number; version: string };
export const appInfo = () => invoke<AppInfo>("app_info");
/** The running app's version (the one in the window title). */
export const appVersion = () => invoke<string>("app_version");

/** One bullet of a release's notes; `scope` is its `**scope**:` prefix. */
export type NoteItem = { scope: string | null; text: string };
/** A heading of a release's notes (`Feat`, `Fix`, …) and its bullets. */
export type NoteSection = { title: string; items: NoteItem[] };
export type ReleaseNotes = { version: string; url: string; sections: NoteSection[] };
/** A newer release on offer: `changes` holds every release newer than `current`, newest first; `url` is the newest's page. */
export type UpdateInfo = { current: string; latest: string; url: string; changes: ReleaseNotes[] };
/** `total` is null when the server didn't say. */
export type UpdateProgress = { received: number; total: number | null };

/** Look for a newer release on GitHub; null when there is none to offer, the check is off, or it failed. */
export const checkUpdate = () => invoke<UpdateInfo | null>("check_update");
/** Don't offer the version on offer again (a newer one still is). */
export const skipUpdate = () => invoke<void>("skip_update");
/** Download and start the installer, then quit (`"launched"`); or open the release page (`"page"`);
 * or nothing more after `cancelUpdate` (`"cancelled"`). */
export const installUpdate = () => invoke<"launched" | "page" | "cancelled">("install_update");
/** Stop the running Update now download; it leaves no file behind. */
export const cancelUpdate = () => invoke<void>("cancel_update");
export const onUpdateProgress = (cb: (p: UpdateProgress) => void): Promise<UnlistenFn> =>
  listen<UpdateProgress>("update-progress", (e) => cb(e.payload));

export const status = () => invoke<Status>("status");
export const addFolder = (path: string) => invoke<RootInfo>("add_folder", { path });
/** Rescan the folder at `path` (everything at the library root). */
export const rescan = (path: string[]) => invoke<void>("rescan", { path });
export const cancelIndex = () => invoke<void>("cancel_index");
export const cancelExtract = () => invoke<void>("cancel_extract");
export const requestThumbs = (high: number[], low: number[]) =>
  invoke<{ ready: ThumbReady[]; pending: number }>("request_thumbs", { high, low });
export const selectThumb = (nodeKey: string, imageKey: string) => invoke<void>("select_thumb", { nodeKey, imageKey });

export type InheritedTag = { tag: Tag; from: string[] };
/** A node by its name and the path of the folder that lists it. */
export type Owner = { name: string; path: string[] };
/** `owner` is set when the node shares its folder with the node above: tag that one instead. */
export type NodeTags = {
  own: Tag[];
  inherited: InheritedTag[];
  /** Generated tags the user removed (hidden tags, not hidden items). */
  hidden: Tag[];
  owner: Owner | null;
  /** The Hidden flag of hidden items. `hideFrom` is the folder above that hides it, if there is one. */
  hide: HideState;
  hideFrom: string[] | null;
};

export const nodeTags = (path: string[], name: string) => invoke<NodeTags>("node_tags", { path, name });
export const addTag = (path: string[], name: string, kind: TagKind, tag: string) =>
  edited(invoke<void>("add_tag", { path, name, kind, tag }));
export const removeTag = (path: string[], name: string, kind: TagKind, tag: string) =>
  edited(invoke<void>("remove_tag", { path, name, kind, tag }));
export const hideTag = (path: string[], name: string, kind: TagKind, tag: string) =>
  edited(invoke<void>("hide_tag", { path, name, kind, tag }));
export const unhideTag = (path: string[], name: string, kind: TagKind, tag: string) =>
  edited(invoke<void>("unhide_tag", { path, name, kind, tag }));
export const allTags = () => invoke<Tag[]>("all_tags");

/** An item: `name` in the folder at `path` (`name === ""` is that folder). */
export type Target = { path: string[]; name: string };

/** One target's tags for the multi-item panel; `covered`: not editable, but its owner is a target too. */
export type TargetTags = { own: Tag[]; hidden: Tag[]; editable: boolean; covered: boolean; hide: HideState };
export type EditOp = "add" | "remove" | "fill";
/** `changed`: targets written; `skipped`: targets that can't be tagged (not counting covered ones). */
export type EditResult = { changed: number; skipped: number };

export const nodesTags = (targets: Target[]) => invoke<TargetTags[]>("nodes_tags", { targets });
export const editTags = (targets: Target[], op: EditOp, kind: TagKind, tag: string) =>
  edited(invoke<EditResult>("edit_tags", { targets, op, kind, tag }));

export const beginDrag = (targets: Target[], showHidden: boolean) => invoke<DragInfo>("begin_drag", { targets, showHidden });
export const extractTo = (targets: Target[], dest: string, showHidden: boolean) =>
  invoke<void>("extract_to", { targets, dest, showHidden });
/** What deleting `targets` would do, or why it can't be done. */
export const deletePlan = (targets: Target[]) => invoke<DeletePlan>("delete_plan", { targets });
/** Delete `targets`, then rescan what changed (`index-progress`, `index-done`). */
export const deleteItems = (targets: Target[]) => invoke<DeleteDone>("delete_items", { targets });

export const onIndexProgress = (cb: (p: IndexProgress) => void): Promise<UnlistenFn> =>
  listen<IndexProgress>("index-progress", (e) => cb(e.payload));
export const onThumbReady = (cb: (r: ThumbReady) => void): Promise<UnlistenFn> =>
  listen<ThumbReady>("thumb-ready", (e) => cb(e.payload));
export const onExtractProgress = (cb: (p: ExtractProgress) => void): Promise<UnlistenFn> =>
  listen<ExtractProgress>("extract-progress", (e) => cb(e.payload));
export const onExtractDone = (cb: (d: ExtractDone) => void): Promise<UnlistenFn> =>
  listen<ExtractDone>("extract-done", (e) => cb(e.payload));
export const onIndexDone = (cb: (d: IndexDone) => void): Promise<UnlistenFn> =>
  listen<IndexDone>("index-done", (e) => {
    infoCache.invalidate();
    cb(e.payload);
  });
