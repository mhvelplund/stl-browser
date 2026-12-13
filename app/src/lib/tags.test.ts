import { test } from "node:test";
import assert from "node:assert/strict";
import { dotKinds, dotLabel, flagOp, groupByKind, hideEntry, hideFrom, hideState, KIND_LABEL, mergeTags, removalAction, supportedState, withoutFlags } from "./tags.ts";

const t = (kind: any, name: string, byUser = false) => ({ kind, name, byUser });

test("dot kinds are distinct and in kind order", () => {
  const tags = [t("creator", "acme"), t("user", "b"), t("user", "a"), t("support", "supported")];
  assert.deepEqual(
    dotKinds(tags, []),
    [
      { kind: "user", inherited: false },
      { kind: "support", inherited: false },
      { kind: "creator", inherited: false },
    ],
  );
  assert.deepEqual(dotKinds([], []), []);
});

test("a kind only inherited gets a dotted dot, an own tag of the kind makes it solid", () => {
  assert.deepEqual(dotKinds([], [t("creator", "acme"), t("user", "wip")]), [
    { kind: "user", inherited: true },
    { kind: "creator", inherited: true },
  ]);
  // one dot per kind: own wins over inherited, whatever the names
  assert.deepEqual(dotKinds([t("user", "a")], [t("user", "b"), t("edition", "5e")]), [
    { kind: "user", inherited: false },
    { kind: "edition", inherited: true },
  ]);
  assert.deepEqual(dotKinds([t("support", "supported")], [t("support", "supported", true)]), [{ kind: "support", inherited: false }]);
});

test("the dots label names inherited tags as such", () => {
  assert.equal(dotLabel([t("user", "a")], []), "Tag: a");
  assert.equal(dotLabel([t("user", "a")], [t("creator", "acme")]), "Tag: a, Creator: acme (from a folder above)");
  assert.equal(dotLabel([], []), "");
});

test("group by kind sorts the names inside a kind", () => {
  const g = groupByKind([t("user", "zed"), t("creator", "zed"), t("user", "alpha"), t("creator", "acme")]);
  assert.deepEqual(
    g.map(([k, ts]) => [k, ts.map((x) => x.name)]),
    [
      ["user", ["alpha", "zed"]],
      ["creator", ["acme", "zed"]],
    ],
  );
});

test("kind labels", () => {
  assert.equal(KIND_LABEL.user, "Tag");
  assert.equal(KIND_LABEL.edition, "Edition");
  assert.equal(KIND_LABEL.support, "Supported");
});

test("removing a user-set tag deletes it, a generated one is hidden", () => {
  assert.equal(removalAction(t("user", "wip", true)), "remove");
  assert.equal(removalAction(t("creator", "zed", true)), "remove");
  assert.equal(removalAction(t("creator", "zed", false)), "hide");
  assert.equal(removalAction(t("edition", "lychee")), "hide");
});

const target = (own: any[], editable = true, covered = false, hide: any = null) => ({ own, hidden: [], editable, covered, hide });

test("merge: shared tags are solid, partial ones faded with a count", () => {
  const m = mergeTags([target([t("user", "wip"), t("user", "paint")]), target([t("user", "wip")]), target([t("user", "wip")])]);
  assert.equal(m.total, 3);
  assert.equal(m.skipped, 0);
  const wip = m.tags.find((x) => x.name === "wip")!;
  const paint = m.tags.find((x) => x.name === "paint")!;
  assert.deepEqual([wip.count, wip.faded], [3, false]);
  assert.deepEqual([paint.count, paint.faded], [1, true]);
  assert.deepEqual(m.tags.map((x) => x.name), ["paint", "wip"]);
});

test("merge: user-set and generated copies of a tag are one entry", () => {
  const m = mergeTags([target([t("support", "supported", true)]), target([t("support", "supported")])]);
  assert.equal(m.tags.length, 1);
  assert.equal(m.tags[0].byUser, true);
  assert.equal(m.tags[0].count, 2);
});

test("merge: targets that can't be tagged are left out; covered ones aren't skipped", () => {
  const m = mergeTags([target([t("user", "a")]), target([t("user", "x")], false), target([t("user", "y")], false, true)]);
  assert.deepEqual(m.tags.map((x) => x.name), ["a"]);
  assert.equal(m.total, 1);
  assert.equal(m.skipped, 1);
});

test("the supported toggle is on, off or mixed over the editable targets", () => {
  const on = [t("support", "supported", true)];
  assert.equal(supportedState([]), "off");
  assert.equal(supportedState([[], [t("user", "a")]]), "off");
  assert.equal(supportedState([on, [t("support", "supported")]]), "on");
  assert.equal(supportedState([on, []]), "mixed");
});

test("a click turns the flag off only when it is on everywhere", () => {
  assert.equal(flagOp("on"), "remove");
  assert.equal(flagOp("off"), "fill");
  assert.equal(flagOp("mixed"), "fill");
});

test("the flag kind is left out of pill lists", () => {
  assert.deepEqual(withoutFlags([t("support", "supported"), t("user", "a")]).map((x) => x.name), ["a"]);
});

test("the hidden dot comes last, solid when own and dotted when inherited", () => {
  assert.deepEqual(dotKinds([t("user", "a")], [], "own"), [
    { kind: "user", inherited: false },
    { kind: "hidden", inherited: false },
  ]);
  assert.deepEqual(dotKinds([], [t("creator", "acme")], "inherited"), [
    { kind: "creator", inherited: true },
    { kind: "hidden", inherited: true },
  ]);
  assert.deepEqual(dotKinds([], [], "own"), [{ kind: "hidden", inherited: false }]);
  assert.deepEqual(dotKinds([], [], null), []);
});

test("the dots label says Hidden, and from a folder above when it is inherited", () => {
  assert.equal(dotLabel([], [], "own"), "Hidden");
  assert.equal(dotLabel([t("user", "a")], [], "inherited"), "Tag: a, Hidden (from a folder above)");
  assert.equal(dotLabel([t("user", "a")], [], null), "Tag: a");
  assert.equal(KIND_LABEL.hidden, "Hidden");
});

test("the Hidden checkbox is checked only for items hidden themselves", () => {
  assert.equal(hideState([]), "off");
  assert.equal(hideState([target([], true, false, "own")]), "on");
  // hidden through a folder above is not the item's own flag
  assert.equal(hideState([target([], true, false, "inherited")]), "off");
  assert.equal(hideState([target([], true, false, "own"), target([], true, false, null)]), "mixed");
  // targets that can't be edited don't count
  assert.equal(hideState([target([], true, false, "own"), target([], false, false, null)]), "on");
  assert.equal(flagOp(hideState([target([], true, false, "own")])), "remove");
  assert.equal(flagOp(hideState([target([], true, false, "inherited")])), "fill");
});

test("the folder an item is hidden through is named", () => {
  assert.equal(hideFrom(["vol", "pack"]), "vol › pack");
  assert.equal(hideFrom([]), "Library");
  assert.equal(hideFrom(null), null);
});

test("the menu offers Unhide only when every selected item is hidden itself", () => {
  assert.deepEqual(hideEntry([{ hide: "own" }]), { label: "Unhide", op: "remove" });
  assert.deepEqual(hideEntry([{ hide: "own" }, { hide: "own" }]), { label: "Unhide", op: "remove" });
  assert.deepEqual(hideEntry([{ hide: "own" }, { hide: null }]), { label: "Hide", op: "fill" });
  assert.deepEqual(hideEntry([{ hide: "inherited" }]), { label: "Hide", op: "fill" });
  assert.deepEqual(hideEntry([{ hide: null }]), { label: "Hide", op: "fill" });
  assert.equal(hideEntry([]), null);
});
