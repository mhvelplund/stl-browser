// Pure helpers for the duplicate archive results (grouped per set, like search hits otherwise).
import type { Duplicates, Hit } from "./api";

export const EMPTY = "No duplicates";
export const MODELS_TIP = "Find duplicates works in the Files view";

/** `1536` → `1.5 KB`; one decimal below 10, whole numbers above; bytes below 1 KB. */
export function humanSize(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let n = bytes;
  let u = 0;
  while (n >= 1024 && u < units.length - 1) {
    n /= 1024;
    u++;
  }
  if (u === 0) return `${bytes} B`;
  return `${n < 10 ? n.toFixed(1) : Math.round(n)} ${units[u]}`;
}

/** The header over a set: `3 copies · 1.5 MB`. */
export const setHeader = (s: { size: number; hits: unknown[] }): string => `${s.hits.length} copies · ${humanSize(s.size)}`;

/** Every set's hits in display order. */
export const flatten = (d: Duplicates): Hit[] => d.sets.flatMap((s) => s.hits);

/** The header of each set, by the index (in `flatten`) of the set's first hit. */
export function headers(d: Duplicates): Map<number, string> {
  const out = new Map<number, string>();
  let at = 0;
  for (const s of d.sets) {
    out.set(at, setHeader(s));
    at += s.hits.length;
  }
  return out;
}

/** The note beside the results when the limit cut some sets off. */
export const note = (d: Duplicates, limit = 1000): string => (d.truncated ? `showing first ${limit}` : "");
