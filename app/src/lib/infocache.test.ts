import { test } from "node:test";
import assert from "node:assert/strict";
import type { FolderInfo } from "./api.ts";
import { createInfoCache, infoKey } from "./infocache.ts";

const info = (files: number): FolderInfo => ({ files, bytes: files, tags: [] });

function fixture() {
  let calls = 0;
  const cache = createInfoCache(async () => info(++calls));
  return { cache, calls: () => calls };
}

test("the key tells views, paths, names and Show hidden apart", () => {
  const a = infoKey("files", ["vol", "a/b"], "x", false);
  assert.notEqual(a, infoKey("models", ["vol", "a/b"], "x", false));
  assert.notEqual(a, infoKey("files", ["vol", "a", "b"], "x", false));
  assert.notEqual(a, infoKey("files", ["vol", "a/b"], "y", false));
  assert.notEqual(a, infoKey("files", ["vol", "a/b"], "x", true));
  assert.equal(a, infoKey("files", ["vol", "a/b"], "x", false));
});

test("a second ask for the same folder is answered from the cache", async () => {
  const { cache, calls } = fixture();
  const ask = () => cache.get("files", ["vol"], "coll", false);
  assert.equal((await ask()).files, 1);
  assert.equal((await ask()).files, 1);
  assert.equal(calls(), 1);
  assert.equal((await cache.get("files", ["vol"], "coll", true)).files, 2);
});

test("invalidating drops the answers", async () => {
  const { cache, calls } = fixture();
  await cache.get("files", [], "vol", false);
  cache.invalidate();
  assert.equal((await cache.get("files", [], "vol", false)).files, 2);
  assert.equal(calls(), 2);
});

test("an answer that was in flight when the cache was invalidated is not kept", async () => {
  let release: (i: FolderInfo) => void = () => {};
  let calls = 0;
  const cache = createInfoCache(() => {
    calls++;
    return calls === 1 ? new Promise<FolderInfo>((r) => (release = r)) : Promise.resolve(info(9));
  });
  const first = cache.get("files", [], "vol", false);
  cache.invalidate();
  release(info(1));
  assert.equal((await first).files, 1);
  assert.equal((await cache.get("files", [], "vol", false)).files, 9);
});

test("a failed ask is not cached", async () => {
  let fail = true;
  const cache = createInfoCache(async () => {
    if (fail) throw new Error("gone");
    return info(3);
  });
  await assert.rejects(cache.get("files", [], "vol", false));
  fail = false;
  assert.equal((await cache.get("files", [], "vol", false)).files, 3);
});
