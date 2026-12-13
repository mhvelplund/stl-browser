import { test } from "node:test";
import assert from "node:assert/strict";
import { applyCompletion, matchFlag, matchTags, matchTerm, tagTermAt } from "./tagcomplete.ts";

const t = (kind: any, name: string) => ({ kind, name, byUser: false });

test("a tag term needs at least one character after tag:", () => {
  assert.equal(tagTermAt("tag:", 4), null);
  assert.deepEqual(tagTermAt("tag:s", 5), { start: 0, end: 5, prefix: "s", kind: "tag" });
});

test("the prefix is what is before the caret, the end is the term's end", () => {
  assert.deepEqual(tagTermAt("tag:sup", 5), { start: 0, end: 7, prefix: "s", kind: "tag" });
});

test("a tag term anywhere in the query, any case", () => {
  assert.deepEqual(tagTermAt("foo TAG:Sc bar", 10), { start: 4, end: 10, prefix: "sc", kind: "tag" });
  assert.deepEqual(tagTermAt("foo  tag:a", 10), { start: 5, end: 10, prefix: "a", kind: "tag" });
});

test("no term when the caret is outside a tag term", () => {
  assert.equal(tagTermAt("foo tag:a", 2), null);
  assert.equal(tagTermAt("tag:a foo", 7), null);
  assert.equal(tagTermAt("tag:a ", 6), null);
  assert.equal(tagTermAt("xtag:a", 6), null);
  assert.equal(tagTermAt("ta", 2), null);
});

test("a caret inside tag: itself is no term", () => {
  assert.equal(tagTermAt("tag:abc", 2), null);
});

test("quoted prefixes keep their spaces", () => {
  assert.deepEqual(tagTermAt('tag:"big b', 10), { start: 0, end: 10, prefix: "big b", kind: "tag" });
  assert.deepEqual(tagTermAt('tag:"big b" x', 8), { start: 0, end: 11, prefix: "big", kind: "tag" });
  assert.equal(tagTermAt('tag:"', 5), null);
  assert.equal(tagTermAt('tag:" ', 6), null);
});

test("past a closed quote is no longer the term", () => {
  assert.equal(tagTermAt('tag:"ab" ', 9), null);
});

test("matches are distinct names with the prefix, sorted", () => {
  const tags = [t("user", "supported"), t("support", "supported"), t("creator", "zed"), t("user", "Sci Fi"), t("user", "base")];
  assert.deepEqual(matchTags(tags, "s"), ["sci fi", "supported"]);
  assert.deepEqual(matchTags(tags, "SU"), ["supported"]);
  // the support kind is the flag, searched with its own prefix
  assert.deepEqual(matchTags([t("support", "supported")], "s"), []);
  assert.deepEqual(matchTags(tags, "sci  f"), ["sci fi"]);
  assert.deepEqual(matchTags(tags, "x"), []);
});

test("completion replaces the whole term and adds a space", () => {
  assert.deepEqual(applyCompletion("tag:s", { start: 0, end: 5, prefix: "s", kind: "tag" }, "supported"), {
    query: "tag:supported ",
    caret: 14,
  });
  assert.deepEqual(applyCompletion("foo tag:supx bar", { start: 4, end: 12, prefix: "s", kind: "tag" }, "supported"), {
    query: "foo tag:supported bar",
    caret: 18,
  });
});

test("multi-word names are quoted", () => {
  assert.deepEqual(applyCompletion('tag:"sci', { start: 0, end: 8, prefix: "sci", kind: "tag" }, "sci fi"), {
    query: 'tag:"sci fi" ',
    caret: 13,
  });
  assert.deepEqual(applyCompletion("tag:sc", { start: 0, end: 6, prefix: "sc", kind: "tag" }, "sci fi"), {
    query: 'tag:"sci fi" ',
    caret: 13,
  });
});

const sup = (prefix: string, start = 0, end = 10 + prefix.length) => ({ start, end, prefix, kind: "supported" as const });

test("a supported term completes with nothing typed", () => {
  assert.deepEqual(tagTermAt("supported:", 10), sup(""));
  assert.deepEqual(tagTermAt("foo SUPPORTED:y", 15), sup("y", 4, 15));
  assert.deepEqual(tagTermAt("supported:yes", 11), { ...sup("y"), end: 13 });
});

test("a supported term is only found at the start of a word and with the caret after the colon", () => {
  assert.equal(tagTermAt("xsupported:", 11), null);
  assert.equal(tagTermAt("supported:", 5), null);
  assert.equal(tagTermAt("supported:yes ", 14), null);
});

test("flag values are yes and no, filtered by what is typed", () => {
  assert.deepEqual(matchFlag(""), ["yes", "no"]);
  assert.deepEqual(matchFlag("Y"), ["yes"]);
  assert.deepEqual(matchFlag("n"), ["no"]);
  assert.deepEqual(matchFlag("x"), []);
  assert.deepEqual(matchTerm([t("user", "yellow")], sup("y")), ["yes"]);
  assert.deepEqual(matchTerm([t("user", "yellow")], { start: 0, end: 5, prefix: "y", kind: "tag" }), ["yellow"]);
});

test("applying a flag completion writes supported:value", () => {
  assert.deepEqual(applyCompletion("supported:", sup(""), "yes"), { query: "supported:yes ", caret: 14 });
  assert.deepEqual(applyCompletion("a supported:n b", sup("n", 2, 13), "no"), { query: "a supported:no b", caret: 15 });
});

const hid = (prefix: string, start = 0, end = 7 + prefix.length) => ({ start, end, prefix, kind: "hidden" as const });

test("a hidden term completes like a supported term, with nothing typed", () => {
  assert.deepEqual(tagTermAt("hidden:", 7), hid(""));
  assert.deepEqual(tagTermAt("foo Hidden:n", 12), hid("n", 4, 12));
  assert.equal(tagTermAt("xhidden:", 8), null);
  assert.deepEqual(matchTerm([t("user", "yellow")], hid("y")), ["yes"]);
  assert.deepEqual(matchTerm([], hid("")), ["yes", "no"]);
});

test("applying a hidden completion writes hidden:value", () => {
  assert.deepEqual(applyCompletion("hidden:", hid(""), "no"), { query: "hidden:no ", caret: 10 });
  assert.deepEqual(applyCompletion("a hidden:y b", hid("y", 2, 10), "yes"), { query: "a hidden:yes b", caret: 13 });
});
