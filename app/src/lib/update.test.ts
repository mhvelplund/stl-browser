import { test } from "node:test";
import assert from "node:assert/strict";
import { headline, progressText, sectionTitle, UPDATE_CHECK_DELAY } from "./update.ts";

test("the headline names both versions", () => {
  assert.equal(headline({ latest: "1.7.0", current: "1.6.0" }), "Version 1.7.0 is available (you have 1.6.0)");
});

test("commitizen headings read as plain words", () => {
  assert.equal(sectionTitle("Feat"), "New");
  assert.equal(sectionTitle("feat"), "New");
  assert.equal(sectionTitle("Fix"), "Fixed");
  assert.equal(sectionTitle("BREAKING CHANGE"), "Breaking changes");
  assert.equal(sectionTitle("Perf"), "Perf");
  assert.equal(sectionTitle(""), "Changes");
});

test("download progress in megabytes, with the total when known", () => {
  assert.equal(progressText(null), "Downloading…");
  assert.equal(progressText({ received: 0, total: null }), "Downloading…");
  assert.equal(progressText({ received: 3 * 1024 * 1024, total: null }), "Downloading… 3.0 MB");
  assert.equal(progressText({ received: 1536 * 1024, total: 12 * 1024 * 1024 }), "Downloading… 1.5 of 12.0 MB");
});

test("the check waits a few seconds after startup", () => {
  assert.ok(UPDATE_CHECK_DELAY >= 2000 && UPDATE_CHECK_DELAY <= 10000);
});
