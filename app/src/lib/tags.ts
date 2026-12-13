import type { HideState, Tag, TagKind, TargetTags } from "./api";

/** Pill order, and dot order (the Hidden dot comes after them). */
export const KIND_ORDER: TagKind[] = ["user", "support", "creator", "edition"];

export const KIND_LABEL: Record<TagKind, string> = {
  user: "Tag",
  support: "Supported",
  creator: "Creator",
  edition: "Edition",
  hidden: "Hidden",
};

/** One dot: a kind, `inherited` when the item has no tag of it itself (drawn dotted). */
export type Dot = { kind: TagKind; inherited: boolean };

/** One dot per kind among `own` and `inherited` tags, in `KIND_ORDER`; solid when `own` has the kind.
 * A hidden item (`hide`) gets a last dot of its own, solid when it is hidden itself, dotted when a folder above hides it. */
export function dotKinds(own: Tag[], inherited: Tag[], hide: HideState = null): Dot[] {
  const mine = new Set(own.map((t) => t.kind));
  const above = new Set(inherited.map((t) => t.kind));
  const dots = KIND_ORDER.filter((k) => mine.has(k) || above.has(k)).map((kind): Dot => ({ kind, inherited: !mine.has(kind) }));
  if (hide) dots.push({ kind: "hidden", inherited: hide === "inherited" });
  return dots;
}

/** The dots' accessible name: every own tag, then the inherited ones marked as such. */
export function dotLabel(own: Tag[], inherited: Tag[], hide: HideState = null): string {
  const part = (t: Tag) => KIND_LABEL[t.kind] + ": " + t.name;
  const parts = [...own.map(part), ...inherited.map((t) => part(t) + " (from a folder above)")];
  if (hide) parts.push(hide === "own" ? "Hidden" : "Hidden (from a folder above)");
  return parts.join(", ");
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

/** The Hidden checkbox over the editable targets: checked only for items hidden themselves; one that is
 * hidden through a folder above counts as off (it shows "via <folder>" instead). */
export function hideState(targets: TargetTags[]): FlagState {
  const editable = targets.filter((t) => t.editable);
  if (editable.length === 0) return "off";
  const on = editable.filter((t) => t.hide === "own").length;
  return on === 0 ? "off" : on === editable.length ? "on" : "mixed";
}

/** The folder a hidden item is hidden through, as a trail ("Library" at the root); `null` without one. */
export function hideFrom(from: string[] | null): string | null {
  return from === null ? null : from.join(" › ") || "Library";
}

/** The context menu's entry for the selected items: Unhide when every one is hidden itself, else Hide. */
export function hideEntry(items: { hide: HideState }[]): { label: "Hide" | "Unhide"; op: "fill" | "remove" } | null {
  if (items.length === 0) return null;
  return items.every((i) => i.hide === "own") ? { label: "Unhide", op: "remove" } : { label: "Hide", op: "fill" };
}
