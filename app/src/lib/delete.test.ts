import { test } from "node:test";
import assert from "node:assert/strict";
import type { DeleteDone, DeletePlan } from "./api.ts";
import { archivesLine, binNote, deleteTargets, heading, isDeleteKey, menuLabel, mergedNote, rows, resultText, summary } from "./delete.ts";

const plan = (n: number, extra: Partial<DeletePlan> = {}): DeletePlan => ({
  items: Array.from({ length: n }, (_, i) => ({ name: `item${i + 1}`, real: [`D:\\x\\Item${i + 1}`] })),
  size: 1536,
  archives: [],
  merged: [],
  bin: "Recycle Bin",
  ...extra,
});

const done = (d: Partial<DeleteDone>): DeleteDone => ({ items: 1, deleted: 1, total: 1, errors: [], ...d });

test("targets keep every item, locked ones too", () => {
  const items = [
    { name: "a", kind: "locked" },
    { name: "b", kind: "file" },
  ];
  assert.deepEqual(deleteTargets(items, () => ["vol"]), [
    { path: ["vol"], name: "a" },
    { path: ["vol"], name: "b" },
  ]);
  assert.deepEqual(deleteTargets([{ name: "h", kind: "file", parent: ["p", "q"] }], (h) => h.parent), [{ path: ["p", "q"], name: "h" }]);
});

test("menu label", () => {
  assert.equal(menuLabel(1), "Delete");
  assert.equal(menuLabel(3), "Delete 3 items");
});

test("heading and summary", () => {
  assert.equal(heading(plan(1)), "Delete item1?");
  assert.equal(heading(plan(4)), "Delete 4 items?");
  assert.equal(summary(plan(1)), "1 item · 1.5 KB");
  assert.equal(summary(plan(4)), "4 items · 1.5 KB");
});

test("up to 10 names, then and N more", () => {
  assert.deepEqual(rows(plan(3)), { rows: plan(3).items, more: "" });
  const r = rows(plan(13));
  assert.equal(r.rows.length, 10);
  assert.equal(r.rows[9].name, "item10");
  assert.equal(r.more, "and 3 more");
  assert.equal(rows(plan(11)).more, "and 1 more");
});

test("archives that will be rewritten", () => {
  assert.equal(archivesLine(plan(1)), "");
  assert.equal(archivesLine(plan(1, { archives: ["D:\\x\\Kit.zip"] })), "This archive will be rewritten without them:");
  assert.equal(archivesLine(plan(1, { archives: ["D:\\x\\Kit.zip", "D:\\x\\Kit.zip!in.7z"] })), "These 2 archives will be rewritten without them:");
});

test("merged folder note", () => {
  assert.equal(mergedNote({ name: "orc", folders: 2 }), "orc stands for 2 folders on disk; all of them are deleted");
});

test("where things go", () => {
  assert.equal(binNote(plan(1)), "They go to the Recycle Bin. A rewritten archive's old copy goes there too.");
  assert.equal(binNote(plan(1, { bin: "Trash" })), "They go to the Trash. A rewritten archive's old copy goes there too.");
  assert.equal(binNote(plan(1, { bin: null })), "They are deleted for good.");
});

test("the result line", () => {
  assert.equal(resultText(done({})), "Deleted 1 item");
  assert.equal(resultText(done({ items: 3, deleted: 4, total: 4 })), "Deleted 3 items");
  assert.equal(resultText(done({ deleted: 0, errors: ["D:\\a.stl: in use"] })), "Could not delete: D:\\a.stl: in use");
  assert.equal(
    resultText(done({ items: 3, deleted: 1, total: 3, errors: ["a: x", "b: y"] })),
    "Deleted 1 of 3 · a: x (+1 more error)",
  );
  assert.equal(resultText(done({ deleted: 0, total: 4, errors: ["a", "b", "c"] })), "Could not delete: a (+2 more errors)");
});

test("the Del key", () => {
  assert.equal(isDeleteKey({ key: "Delete", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false }), true);
  assert.equal(isDeleteKey({ key: "Delete", ctrlKey: true, metaKey: false, altKey: false, shiftKey: false }), false);
  assert.equal(isDeleteKey({ key: "Delete", ctrlKey: false, metaKey: false, altKey: false, shiftKey: true }), false);
  assert.equal(isDeleteKey({ key: "Backspace", ctrlKey: false, metaKey: true, altKey: false, shiftKey: false }), true);
  assert.equal(isDeleteKey({ key: "Backspace", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false }), false);
});
