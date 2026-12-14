// Delete: the menu entry, the Del key, the confirmation's text and the result line.
import type { DeleteDone, DeleteItem, DeletePlan, Merged, Target } from "./api.ts";
import { humanSize } from "./dupes.ts";

/** How many names the confirmation lists before "and N more". */
export const MAX_NAMES = 10;

const n = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

/** What a delete of `items` sends: every item, locked archives included (they are deleted whole). */
export const deleteTargets = <T extends { name: string }>(items: T[], pathOf: (i: T) => string[]): Target[] =>
  items.map((i) => ({ path: pathOf(i), name: i.name }));

/** The context menu entry: "Delete", or "Delete N items" for a selection. */
export const menuLabel = (count: number): string => (count > 1 ? `Delete ${count} items` : "Delete");

/** Del deletes the selection; so does Cmd+Backspace (macOS keyboards have no Del key). Plain
 * Backspace goes up, and modified Dels are left alone. */
export function isDeleteKey(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): boolean {
  if (e.key === "Delete") return !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey;
  return e.key === "Backspace" && e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey;
}

/** The confirmation's heading: "Delete orc?" or "Delete 4 items?". */
export const heading = (p: DeletePlan): string =>
  p.items.length === 1 ? `Delete ${p.items[0].name}?` : `Delete ${p.items.length} items?`;

/** `4 items · 1.5 KB` */
export const summary = (p: DeletePlan): string => `${n(p.items.length, "item")} · ${humanSize(p.size)}`;

/** The items to list (at most `MAX_NAMES`) and the line for the rest ("and 3 more", or ""). */
export function rows(p: DeletePlan, max = MAX_NAMES): { rows: DeleteItem[]; more: string } {
  const rest = p.items.length - max;
  return { rows: p.items.slice(0, max), more: rest > 0 ? `and ${rest} more` : "" };
}

/** The warning above the archives that will be rewritten; "" when there are none. */
export function archivesLine(p: DeletePlan): string {
  if (!p.archives.length) return "";
  return p.archives.length === 1
    ? "This archive will be rewritten without them:"
    : `These ${p.archives.length} archives will be rewritten without them:`;
}

/** The note for a merged folder that stands for several folders on disk. */
export const mergedNote = (m: Merged): string => `${m.name} stands for ${m.folders} folders on disk; all of them are deleted`;

/** Where deleted things go. */
export const binNote = (p: DeletePlan): string =>
  p.bin ? `They go to the ${p.bin}. A rewritten archive's old copy goes there too.` : "They are deleted for good.";

/** The status bar line after a delete. */
export function resultText(d: DeleteDone): string {
  if (!d.errors.length) return `Deleted ${n(d.items, "item")}`;
  const more = d.errors.length > 1 ? ` (+${d.errors.length - 1} more error${d.errors.length > 2 ? "s" : ""})` : "";
  if (!d.deleted) return `Could not delete: ${d.errors[0]}${more}`;
  return `Deleted ${d.deleted} of ${d.total} · ${d.errors[0]}${more}`;
}
