// Pure parts of the folder info box: size and file text, the tag rows (order and cap), the
// rest delay and where the box goes.
import type { TagCount } from "./api";

/** How long the pointer must rest on a folder before its box opens. */
export const REST_MS = 500;

/** The most tag rows the box lists; the rest become a `+k more` line. */
export const MAX_TAG_ROWS = 8;

/** Decimal megabytes with one decimal (`315.4 MB`); `0 MB` for nothing and `< 0.1 MB` for a tiny sum. */
export function formatMB(bytes: number): string {
  if (bytes <= 0) return "0 MB";
  if (bytes < 100_000) return "< 0.1 MB";
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** The summary line: `12 files · 315.4 MB`. */
export const summary = (i: { files: number; bytes: number }): string =>
  `${i.files} ${i.files === 1 ? "file" : "files"} · ${formatMB(i.bytes)}`;

const KIND_RANK: Record<string, number> = { user: 0, support: 1, creator: 2, edition: 3, hidden: 4 };

/** The rows to list: by kind (user, supported, creator, edition, hidden), then count (most first),
 * then name, cut to `max`; `more` counts the rows left out. */
export function tagRows(tags: TagCount[], max = MAX_TAG_ROWS): { rows: TagCount[]; more: number } {
  const sorted = [...tags].sort(
    (a, b) => (KIND_RANK[a.kind] ?? 9) - (KIND_RANK[b.kind] ?? 9) || b.count - a.count || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0),
  );
  return { rows: sorted.slice(0, max), more: Math.max(0, sorted.length - max) };
}

/** The line after the rows: `+3 more`. */
export const moreLabel = (k: number): string => `+${k} more`;

/** What a row calls its tag: the flags read `Supported` and `Hidden`. */
export function rowLabel(t: TagCount): string {
  if (t.kind === "support") return "Supported";
  if (t.kind === "hidden") return "Hidden";
  return t.name;
}

/** Whether the pointer left the spot where the rest began (a few pixels of jitter don't count). */
export const movedAway = (from: { x: number; y: number }, x: number, y: number, slop = 4): boolean =>
  Math.abs(x - from.x) > slop || Math.abs(y - from.y) > slop;

const MARGIN = 8;

/** Where the box goes: below and right of the pointer, flipped to the other side at a window edge,
 * and always inside the window (the top-left margin wins when the box is bigger than the window). */
export function place(
  at: { x: number; y: number },
  size: { width: number; height: number },
  win: { width: number; height: number },
): { left: number; top: number } {
  let left = at.x + 14;
  let top = at.y + 22;
  if (left + size.width > win.width - MARGIN) left = at.x - 14 - size.width;
  if (top + size.height > win.height - MARGIN) top = at.y - MARGIN - size.height;
  return {
    left: Math.max(MARGIN, Math.min(left, win.width - size.width - MARGIN)),
    top: Math.max(MARGIN, Math.min(top, win.height - size.height - MARGIN)),
  };
}
