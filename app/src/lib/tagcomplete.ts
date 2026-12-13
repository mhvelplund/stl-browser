// Pure helpers for completing `tag:`, `supported:` and `hidden:` terms in the search bar.
import type { Tag } from "./api";

/** Which search prefix a term has: `tag:` names a tag, `supported:` and `hidden:` take `yes` or `no`. */
export type TermKind = "tag" | "supported" | "hidden";

const PREFIXES: [TermKind, string][] = [
  ["tag", "tag:"],
  ["supported", "supported:"],
  ["hidden", "hidden:"],
];

/** The values of `supported:` and `hidden:`, offered with nothing typed yet. */
export const FLAG_VALUES = ["yes", "no"];

/** The term under the caret: its span in the query and the (normalised) value typed before the caret. */
export type TagTerm = { start: number; end: number; prefix: string; kind: TermKind };

const isSpace = (c: string) => /\s/.test(c);

/** Like the Rust `normalize`: lowercase, whitespace runs collapsed, trimmed. */
const normalize = (s: string) => s.toLowerCase().split(/\s+/).filter(Boolean).join(" ");

/** A prefix keeps a trailing space ("big " should not match "bigger"). */
const normalizePrefix = (s: string) => s.toLowerCase().replace(/\s+/g, " ").trimStart();

function nextSpace(q: string, from: number): number {
  let i = from;
  while (i < q.length && !isSpace(q[i])) i++;
  return i;
}

/** The `tag:`, `supported:` or `hidden:` term the caret is in, split the way `parse_query` splits it; `null` without
 * one. A `tag:` term needs a character typed after the colon, the flag terms don't. */
export function tagTermAt(query: string, caret: number): TagTerm | null {
  let i = 0;
  while (i < query.length) {
    while (i < query.length && isSpace(query[i])) i++;
    if (i >= query.length) break;
    const start = i;
    const found = PREFIXES.find(([, p]) => query.slice(i, i + p.length).toLowerCase() === p);
    if (!found) {
      i = nextSpace(query, i);
      continue;
    }
    const [kind, word] = found;
    const after = i + word.length;
    let valueStart: number, valueEnd: number, end: number;
    if (query[after] === '"') {
      const close = query.indexOf('"', after + 1);
      valueStart = after + 1;
      valueEnd = close < 0 ? query.length : close;
      end = close < 0 ? query.length : close + 1;
    } else {
      valueStart = after;
      end = valueEnd = nextSpace(query, after);
    }
    if (caret >= valueStart && caret <= valueEnd) {
      const prefix = normalizePrefix(query.slice(valueStart, caret));
      return prefix || kind !== "tag" ? { start, end, prefix, kind } : null;
    }
    i = end;
  }
  return null;
}

/** The values of a flag term (`supported:`, `hidden:`) starting with `prefix`. */
export function matchFlag(prefix: string): string[] {
  const p = normalizePrefix(prefix);
  return FLAG_VALUES.filter((v) => v.startsWith(p));
}

/** The completions for a term: the flag values, or the distinct tag names starting with its prefix. */
export function matchTerm(tags: Tag[], term: TagTerm): string[] {
  return term.kind === "tag" ? matchTags(tags, term.prefix) : matchFlag(term.prefix);
}

/** The distinct tag names (any kind but the flags) starting with `prefix`, sorted. */
export function matchTags(tags: Tag[], prefix: string): string[] {
  const p = normalizePrefix(prefix);
  const names = new Set<string>();
  for (const t of tags) {
    if (t.kind === "support" || t.kind === "hidden") continue;
    const n = normalize(t.name);
    if (n && n.startsWith(p)) names.add(n);
  }
  return [...names].sort();
}

/** Replace `term` with `tag:name` (quoted when it has a space) or `supported:yes` / `hidden:no`, followed by one space; the caret goes after it. */
export function applyCompletion(query: string, term: TagTerm, name: string): { query: string; caret: number } {
  const word = `${term.kind}:`;
  const text = /\s/.test(name) ? `${word}"${name}"` : `${word}${name}`;
  const rest = query.slice(term.end);
  const space = rest !== "" && isSpace(rest[0]) ? "" : " ";
  return { query: query.slice(0, term.start) + text + space + rest, caret: term.start + text.length + 1 };
}
