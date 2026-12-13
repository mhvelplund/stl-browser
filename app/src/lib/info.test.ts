import { test } from "node:test";
import assert from "node:assert/strict";
import type { TagCount } from "./api.ts";
import { MAX_TAG_ROWS, REST_MS, formatMB, moreLabel, movedAway, place, rowLabel, summary, tagRows } from "./info.ts";

const row = (kind: TagCount["kind"], name: string, count: number): TagCount => ({ kind, name, count });

test("megabytes are decimal with one decimal", () => {
  assert.equal(formatMB(0), "0 MB");
  assert.equal(formatMB(315_400_000), "315.4 MB");
  assert.equal(formatMB(1_000_000), "1.0 MB");
  assert.equal(formatMB(2_560_000_000), "2560.0 MB");
});

test("a tiny non-zero size reads < 0.1 MB", () => {
  assert.equal(formatMB(1), "< 0.1 MB");
  assert.equal(formatMB(99_999), "< 0.1 MB");
  assert.equal(formatMB(100_000), "0.1 MB");
});

test("the summary counts files and shows the size", () => {
  assert.equal(summary({ files: 12, bytes: 315_400_000 }), "12 files · 315.4 MB");
  assert.equal(summary({ files: 1, bytes: 2_000_000 }), "1 file · 2.0 MB");
  assert.equal(summary({ files: 0, bytes: 0 }), "0 files · 0 MB");
});

test("rows run by kind, then count, then name", () => {
  const { rows } = tagRows([
    row("edition", "5e", 9),
    row("user", "amy", 1),
    row("hidden", "hidden", 2),
    row("creator", "acme", 3),
    row("user", "zed", 4),
    row("support", "supported", 2),
    row("user", "bob", 1),
  ]);
  assert.deepEqual(
    rows.map((r) => `${r.kind}:${r.name}:${r.count}`),
    ["user:zed:4", "user:amy:1", "user:bob:1", "support:supported:2", "creator:acme:3", "edition:5e:9", "hidden:hidden:2"],
  );
});

test("at most 8 rows show, and the rest are counted", () => {
  const many = Array.from({ length: 11 }, (_, i) => row("user", `t${String(i).padStart(2, "0")}`, 1));
  const { rows, more } = tagRows(many);
  assert.equal(MAX_TAG_ROWS, 8);
  assert.equal(rows.length, 8);
  assert.equal(more, 3);
  assert.equal(moreLabel(more), "+3 more");
  // the cut keeps the order: the ones left out are the last ones
  assert.equal(rows[7].name, "t07");
});

test("exactly 8 rows have no more line", () => {
  const { rows, more } = tagRows(Array.from({ length: 8 }, (_, i) => row("user", `t${i}`, 1)));
  assert.equal(rows.length, 8);
  assert.equal(more, 0);
});

test("no tagged files give no rows", () => {
  assert.deepEqual(tagRows([]), { rows: [], more: 0 });
});

test("the pointer rests for half a second before the box opens", () => {
  assert.equal(REST_MS, 500);
});

test("a few pixels of jitter keep the pointer at rest, more restarts the wait", () => {
  assert.equal(movedAway({ x: 10, y: 10 }, 12, 11), false);
  assert.equal(movedAway({ x: 10, y: 10 }, 10, 10), false);
  assert.equal(movedAway({ x: 10, y: 10 }, 20, 10), true);
  assert.equal(movedAway({ x: 10, y: 10 }, 10, 3), true);
});

const WIN = { width: 800, height: 600 };

test("the box opens below and right of the pointer", () => {
  assert.deepEqual(place({ x: 100, y: 100 }, { width: 200, height: 100 }, WIN), { left: 114, top: 122 });
});

test("the box flips to the other side of the pointer at the window edges", () => {
  // no room on the right: it goes left of the pointer
  assert.deepEqual(place({ x: 700, y: 100 }, { width: 200, height: 100 }, WIN), { left: 486, top: 122 });
  // no room below: it goes above the pointer
  assert.deepEqual(place({ x: 100, y: 550 }, { width: 200, height: 100 }, WIN), { left: 114, top: 442 });
});

test("the box never leaves the window", () => {
  const p = place({ x: 790, y: 590 }, { width: 300, height: 200 }, WIN);
  assert.ok(p.left >= 8 && p.left + 300 <= 800 - 8, JSON.stringify(p));
  assert.ok(p.top >= 8 && p.top + 200 <= 600 - 8, JSON.stringify(p));
  // bigger than the window: pinned to the top-left margin
  assert.deepEqual(place({ x: 5, y: 5 }, { width: 900, height: 700 }, WIN), { left: 8, top: 8 });
});

test("the flags read Supported and Hidden, other tags their name", () => {
  assert.equal(rowLabel(row("support", "supported", 1)), "Supported");
  assert.equal(rowLabel(row("hidden", "hidden", 1)), "Hidden");
  assert.equal(rowLabel(row("creator", "acme", 1)), "acme");
});
