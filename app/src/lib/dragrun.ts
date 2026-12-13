// The status-bar line for a drag that left something out.
import type { DragInfo } from "./api.ts";

const n = (count: number, word: string) => `${count} ${word}${count === 1 ? "" : "s"}`;

/** What a drag left out: locked or too long items, and the files of hidden items (Show hidden is off). Empty when nothing. */
export function dragHint(info: DragInfo): string {
  const parts: string[] = [];
  if (info.skipped) parts.push(`${n(info.skipped, "item")} left out of the drag (locked, or path too long)`);
  if (info.hidden) parts.push(`${n(info.hidden, "hidden file")} left out of the drag (Show hidden is off)`);
  return parts.join(" · ");
}
