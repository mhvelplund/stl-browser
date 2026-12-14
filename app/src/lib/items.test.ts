import { test } from "node:test";
import assert from "node:assert/strict";
import { exportTargets, folderSummary, subtitle } from "./items.ts";
import type { Item, Listing } from "./api.ts";

const base: Item = {
  name: "",
  kind: "folder",
  key: "",
  real: [],
  badge: null,
  fileKind: null,
  openable: true,
  children: 3,
  files: 7,
  images: 0,
  composite: [],
  pics: [],
  slot: 0,
  hide: null,
  tags: [],
  inherited: [],
};

test("subtitles", () => {
  assert.equal(subtitle({ ...base, name: "f", kind: "folder" }), "3 items · 7 files");
  assert.equal(subtitle({ ...base, name: "f", kind: "folder", children: 1, files: 1 }), "1 item · 1 file");
  assert.equal(subtitle({ ...base, name: "kit", kind: "archive", badge: "ZIP" }), "3 items · 7 files");
  assert.equal(subtitle({ ...base, name: "orc.stl", kind: "file", fileKind: "model", openable: false }), "STL");
  assert.equal(subtitle({ ...base, name: "a.jpg", kind: "image", openable: false }), "JPG");
  assert.equal(subtitle({ ...base, name: "readme", kind: "file", fileKind: "doc", openable: false }), "doc");
  assert.equal(subtitle({ ...base, name: "x", kind: "locked", badge: "RAR", openable: false }), "password-protected RAR");
});

test("folder summary", () => {
  const l: Listing = { path: [], name: "", key: "", real: [], files: 5, images: 1, items: [base, base] };
  assert.equal(folderSummary(l), "2 items · 5 files");
  assert.equal(folderSummary({ ...l, items: [base], files: 1 }), "1 item · 1 file");
});

test("export targets keep locked items (Rust counts them as left out) unless all are locked", () => {
  const items = [
    { name: "a", kind: "folder", path: ["x"] },
    { name: "b", kind: "locked", path: ["y"] },
  ];
  assert.deepEqual(exportTargets(items, (i) => i.path), [
    { path: ["x"], name: "a" },
    { path: ["y"], name: "b" },
  ]);
  assert.deepEqual(exportTargets([items[1]], (i) => i.path), []);
  assert.deepEqual(exportTargets([], (i: { name: string; kind: string }) => []), []);
});
