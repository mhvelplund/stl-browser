import { test } from "node:test";
import assert from "node:assert/strict";
import type { Duplicates, Hit } from "./api.ts";
import { flatten, headers, humanSize, note, setHeader } from "./dupes.ts";

const hit = (name: string) => ({ name, parent: ["vol"], marks: [] }) as unknown as Hit;
const found = (truncated = false): Duplicates => ({
  path: [],
  truncated,
  sets: [
    { size: 3 * 1024 * 1024, hits: [hit("a"), hit("b"), hit("c")] },
    { size: 900, hits: [hit("d"), hit("e")] },
  ],
});

test("human sizes", () => {
  assert.equal(humanSize(0), "0 B");
  assert.equal(humanSize(900), "900 B");
  assert.equal(humanSize(1536), "1.5 KB");
  assert.equal(humanSize(12 * 1024 * 1024), "12 MB");
  assert.equal(humanSize(5 * 1024 ** 3), "5.0 GB");
});

test("a set's header counts its copies and shows the size", () => {
  assert.equal(setHeader(found().sets[0]), "3 copies · 3.0 MB");
  assert.equal(setHeader(found().sets[1]), "2 copies · 900 B");
});

test("hits are flattened set by set, with a header at each set's first", () => {
  assert.deepEqual(flatten(found()).map((h) => h.name), ["a", "b", "c", "d", "e"]);
  assert.deepEqual([...headers(found())], [
    [0, "3 copies · 3.0 MB"],
    [3, "2 copies · 900 B"],
  ]);
});

test("the note appears when the limit cut sets off", () => {
  assert.equal(note(found()), "");
  assert.equal(note(found(true)), "showing first 1000");
});
