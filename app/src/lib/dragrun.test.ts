import { test } from "node:test";
import assert from "node:assert/strict";
import { dragHint } from "./dragrun.ts";

test("a clean drag has nothing to say", () => {
  assert.equal(dragHint({ files: 4, skipped: 0, hidden: 0 }), "");
});

test("left-out items are named, locked and long ones apart from hidden ones", () => {
  assert.equal(dragHint({ files: 4, skipped: 1, hidden: 0 }), "1 item left out of the drag (locked, or path too long)");
  assert.equal(dragHint({ files: 4, skipped: 2, hidden: 0 }), "2 items left out of the drag (locked, or path too long)");
  assert.equal(dragHint({ files: 4, skipped: 0, hidden: 1 }), "1 hidden file left out of the drag (Show hidden is off)");
  assert.equal(
    dragHint({ files: 4, skipped: 2, hidden: 5 }),
    "2 items left out of the drag (locked, or path too long) · 5 hidden files left out of the drag (Show hidden is off)",
  );
});
