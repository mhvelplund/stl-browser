import type { Tag, TagKind, TargetTags } from "./api";

/** Dot and pill order. */
export const KIND_ORDER: TagKind[] = ["user", "support", "creator", "edition"];

export const KIND_LABEL: Record<TagKind, string> = {
  user: "Tag",
  support: "Supported",
  creator: "Creator",
  edition: "Edition",
};

/** One dot: a kind, `inherited` when the item has no tag of it itself (drawn dotted). */
export type Dot = { kind: TagKind; inherited: boolean };

/** One dot per kind among `own` and `inherited` tags, in `KIND_ORDER`; solid when `own` has the kind. */
export function dotKinds(own: Tag[], inherited: Tag[]): Dot[] {
  const mine = new Set(own.map((t) => t.kind));
  const above = new Set(inherited.map((t) => t.kind));
  return KIND_ORDER.filter((k) => mine.has(k) || above.has(k)).map((kind) => ({ kind, inherited: !mine.has(kind) }));
}

/** The dots' accessible name: every own tag, then the inherited ones marked as such. */
export function dotLabel(own: Tag[], inherited: Tag[]): string {
  const part = (t: Tag) => KIND_LABEL[t.kind] + ": " + t.name;
  return [...own.map(part), ...inherited.map((t) => part(t) + " (from a folder above)")].join(", ");
}

/** The tags per kind, in `KIND_ORDER` (kinds without tags left out), names sorted. */
export function groupByKind(tags: Tag[]): [TagKind, Tag[]][] {
  const out: [TagKind, Tag[]][] = [];
  for (const k of KIND_ORDER) {
    const of = tags.filter((t) => t.kind === k).sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    if (of.length) out.push([k, of]);
  }
  return out;
}

/** What × does on a pill: a user-set tag is removed, a generated one is hidden. */
export function removalAction(tag: Tag): "remove" | "hide" {
  return tag.byUser ? "remove" : "hide";
}

/** A tag over a selection: `count` of the editable targets have it; `faded` when not all do. */
export type MergedTag = Tag & { count: number; faded: boolean };

/** The union of the editable targets' own tags by (kind, name), sorted by kind then name.
 * `byUser` is true when any target has it user-set. `skipped` counts targets that can't be
 * tagged and aren't covered by their owner. */
export function mergeTags(targets: TargetTags[]): { tags: MergedTag[]; total: number; skipped: number } {
  const editable = targets.filter((t) => t.editable);
  const by = new Map<string, MergedTag>();
  for (const t of editable) {
    const seen = new Set<string>();
    for (const tag of t.own) {
      const key = tag.kind + ":" + tag.name;
      const m = by.get(key) ?? { kind: tag.kind, name: tag.name, byUser: false, count: 0, faded: false };
      m.byUser ||= tag.byUser;
      if (!seen.has(key)) m.count++;
      seen.add(key);
      by.set(key, m);
    }
  }
  const tags = groupByKind([...by.values()]).flatMap(([, ts]) => ts as MergedTag[]);
  for (const m of tags) m.faded = m.count < editable.length;
  return { tags, total: editable.length, skipped: targets.filter((t) => !t.editable && !t.covered).length };
}

/** A flag (Supported) over one or more targets: on for all, off for all, or mixed. */
export type FlagState = "on" | "off" | "mixed";

/** The state of the Supported flag from each editable target's own tags. */
export function supportedState(owns: Tag[][]): FlagState {
  if (owns.length === 0) return "off";
  const on = owns.filter((own) => own.some((t) => t.kind === "support")).length;
  return on === 0 ? "off" : on === owns.length ? "on" : "mixed";
}

/** What clicking the toggle does: turn it off when it is on everywhere, else on for all. */
export function flagOp(state: FlagState): "fill" | "remove" {
  return state === "on" ? "remove" : "fill";
}

/** The tags without the flag kinds, which the toggle shows instead of pills. */
export function withoutFlags<T extends Tag>(tags: T[]): T[] {
  return tags.filter((t) => t.kind !== "support");
}
