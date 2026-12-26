import { test } from "node:test";
import assert from "node:assert/strict";
import {
  cell, clip, columnLabel, createFilter, fieldPage, keyPositions, keyText,
  pageRange, parseReport,
} from "../model.ts";
import { sample } from "./fixture.mjs";

test("reads versioned exports and rejects unknown data versions", () => {
  const report = sample();
  assert.deepEqual(parseReport(JSON.stringify(report)), report);
  assert.throws(() => parseReport(JSON.stringify({ ...report, version: 2 })));
  assert.throws(() => parseReport(JSON.stringify({ ...report, scope: "Invalid" })));
});

test("keeps compound keys in the chosen order and preserves leading zeroes", () => {
  const report = sample();
  report.keys.reverse();
  const positions = keyPositions(report);
  assert.deepEqual(positions, [1, 0]);
  assert.equal(keyText(report.rows[1], positions), "01 / SO-240109");
  assert.equal(keyText(report.rows[2], positions), "01 / SO-240110");
});

test("searches both tables and issues, with whitespace separating literal terms", () => {
  const report = sample();
  const filter = createFilter(report);
  assert.equal(filter(null, "已发货  so-240108   168.00").all, 1);
  assert.equal(filter(null, "附加值 字段数").counts.Conflict, 1);
  assert.equal(filter(null, ".*").all, 0);
  assert.deepEqual(filter("Changed", "杭州").matches, report.rows.slice(0, 1));
  assert.deepEqual(filter("Added", "").counts, { Added: 1, Changed: 1, Conflict: 1, Removed: 1 });
  assert.equal(filter(null, "  ").all, 4);
});

test("searches only embedded data even if the source summary covers many more rows", () => {
  const report = { ...sample(4), total: 2_000_000, truncated: true };
  assert.equal(createFilter(report)(null, "").all, 4);
});

test("displays extra and absent fields without treating them as empty strings", () => {
  const report = sample();
  assert.equal(cell(null, 3), "—");
  assert.equal(cell({ values: [""] }, 0), "空值");
  assert.equal(cell({ values: [""] }, 1), "缺少字段");
  assert.equal(columnLabel(report, 7), "额外字段 1");
  assert.deepEqual(fieldPage(report, report.rows[3], true).indexes, [0, 1, 2, 3, 4, 5, 6, 7]);
  assert.deepEqual(fieldPage(report, report.rows[0], true).indexes, [4, 5, 6]);
});

test("pages extremely wide records and sparse changes independently", () => {
  const report = sample(1);
  report.headers.length = 1_000_000;
  const row = report.rows[0];
  row.changed = Array.from({ length: 66 }, (_, i) => i * 1000);
  const fields = fieldPage(report, row, false, 999_999);
  assert.equal(fields.indexes.length, 64);
  assert.equal(fields.indexes.at(-1), 999_999);
  assert.deepEqual(fieldPage(report, row, true, 64).indexes, [64_000, 65_000]);
});

test("limits previews without leaving a dangling high surrogate", () => {
  assert.equal(clip("甲🔍乙", 2), "甲…");
  assert.equal(clip("甲🔍乙", 3), "甲🔍…");
  assert.equal(clip("甲🔍乙", 4), "甲🔍乙");
});

test("supports empty results and partially filled last pages", () => {
  assert.deepEqual(pageRange(0, 0), { start: 0, end: 0, page: 0, pages: 0 });
  assert.deepEqual(pageRange(3, 0), { start: 0, end: 3, page: 1, pages: 1 });
  assert.deepEqual(pageRange(103, 100), { start: 100, end: 103, page: 3, pages: 3 });
  assert.deepEqual(pageRange(100, 99), { start: 50, end: 100, page: 2, pages: 2 });
});
