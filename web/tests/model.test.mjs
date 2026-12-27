import { test } from "node:test";
import assert from "node:assert/strict";
import {
  cell, clip, columnLabel, createFilter, displayCell, fieldPage, fieldValue, firstDifference, keyParts, keyPositions, keyText,
  pageRange, parseReport, scopePage,
} from "../model.ts";
import { irregular, sample, scoped } from "./fixture.mjs";
import differences from "../../tests/fixtures/field_differences.json" with { type: "json" };

test("reads versioned exports and rejects unknown data versions", () => {
  const report = sample();
  assert.deepEqual(parseReport(JSON.stringify(report)), report);
  assert.throws(() => parseReport(JSON.stringify({ ...report, version: 2 })));
  assert.throws(() => parseReport(JSON.stringify({ ...report, scope: "Invalid" })));
});

test("checks that the column scope matches the projected headers, key order and exclusions", () => {
  const report = scoped();
  assert.deepEqual(parseReport(JSON.stringify(report)), report);
  for (const mutate of [
    scope => scope.keys.reverse(),
    scope => scope.pairs.reverse(),
    scope => { scope.pairs[1].right = scope.pairs[0].right; },
    scope => scope.ignored_left.push(scope.keys[0]),
    scope => scope.ignored_right.push(scope.pairs[0].right),
    scope => scope.ignored_right.push(null),
    scope => scope.ignored_left.push(""),
    scope => scope.ignored_right.push(" \u0085 "),
    scope => { scope.pairs[2].right = "\t\u3000"; },
    scope => scope.pairs.pop(),
  ]) {
    const bad = structuredClone(report);
    mutate(bad.column_scope);
    assert.throws(() => parseReport(JSON.stringify(bad)));
  }
});

test("finds both names of a renamed column and keeps scope metadata out of record searches", () => {
  const report = scoped();
  const scope = report.column_scope;
  assert.deepEqual(fieldPage(report, report.rows[0], true, 0, "结算").indexes, [5]);
  assert.deepEqual(fieldPage(report, report.rows[0], false, 0, "订单号").indexes, [0]);
  assert.deepEqual(scopePage(scope, "keys", "", 0).rows.map(r => [r.left, r.right, r.key]),
    [["明细编号", "明细编号", 1], ["订单号", "订单编号", 2]]);
  assert.equal(scopePage(scope, "renamed", "", 0).count, 2);
  assert.equal(scopePage(scope, "pairs", "结算单价", 0).rows[0].left, "单价");
  assert.equal(scopePage(scope, "ignored", "时间", 0).count, 2);
  for (const name of ["原表", "审核人", "结算单价", "更新时间"]) {
    assert.equal(createFilter(report)(null, name).all, 0);
  }
});

test("keeps a bounded column list for the widest report and one-sided exclusions", () => {
  const { column_scope: scope } = scoped(0, 40);
  scope.ignored_left = ["审核人"];
  scope.ignored_right = [];
  assert.equal(scopePage(scope, "ignored", "", 0).rows[0].right, undefined);
  const widest = scoped(0, 16384).column_scope;
  widest.ignored_left = widest.ignored_right = [];
  const last = scopePage(widest, "pairs", "", 16320);
  assert.equal(last.rows.length, 64);
  assert.equal(last.page, 256);
  assert.equal(last.rows.at(-1).left, "商品属性16384");
  const narrowed = scopePage(widest, "pairs", "商品属性16384", last.start);
  assert.equal(narrowed.page, 1);
  assert.equal(narrowed.rows[0].left, "商品属性16384");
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

test("keeps the exact duplicate or advances from it and wraps once", () => {
  const report = sample(150);
  const duplicate = report.rows[119];
  duplicate.left.values = [...report.rows[3].left.values];
  const filter = createFilter(report);
  const narrowed = filter("Conflict", "SO-240111", duplicate);
  assert.equal(narrowed.matches.length, 2);
  assert.equal(narrowed.matches[narrowed.selected], duplicate);
  assert.equal(filter(null, "", duplicate).selected, 119);
  const forward = filter("Added", "", duplicate);
  assert.equal(forward.matches[forward.selected], report.rows[121]);
  const wrapped = filter(null, "SO-240108", duplicate);
  assert.equal(wrapped.matches[wrapped.selected], report.rows[0]);
  assert.equal(filter("Changed", "no match", duplicate).selected, 0);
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

test("keeps projected gaps out of raw text, key values and record searches", () => {
  const report = parseReport(JSON.stringify(irregular()));
  const [short, extra] = report.rows;
  const source = short.right;
  assert.equal(fieldValue(source, 5), undefined);
  assert.equal(fieldValue(source, 4), "");
  assert.equal(fieldValue(extra.left, 3), " ");
  assert.equal(fieldValue(extra.left, 7), "");
  assert.deepEqual(displayCell(source, 5), { state: "missing", text: "缺少字段" });
  assert.deepEqual(displayCell(source, 4), { state: "empty", text: "空值" });
  assert.deepEqual(displayCell(extra.left, 0), { state: null, text: "缺少字段" });
  assert.deepEqual(displayCell(extra.left, 2), { state: null, text: "空值" });
  const indexes = keyPositions(report);
  assert.equal(keyParts(short, indexes).visible[1].state, "missing");
  assert.equal(keyParts(extra, indexes).visible[1].state, null);
  assert.deepEqual(fieldPage(report, short, false, 0, "结算").indexes, [5]);
  for (const term of ["空值", "缺少字段"]) {
    assert.deepEqual(createFilter(report)(null, term).matches, [extra]);
  }
  // Reports without explicit metadata must not infer missing columns from
  // issue wording or from a placeholder that might be a genuine empty cell.
  delete source.missing;
  assert.equal(displayCell(source, 5).state, "empty");
});

test("rejects invalid presence metadata before it can hide real text", () => {
  for (const bad of [null, true, {}, [], "0", [null], [0.5], [-1], ["0"], [0, 0], [5, 3], [1], [7]]) {
    const report = irregular();
    report.rows[0].right.missing = bad;
    assert.throws(() => parseReport(JSON.stringify(report)));
  }
  const report = irregular();
  report.rows[0].kind = "Added";
  assert.throws(() => parseReport(JSON.stringify(report)));
  report.rows[0].kind = "Conflict";
  report.rows[0].right.values.push("");
  assert.throws(() => parseReport(JSON.stringify(report)));
});

test("looks up sparse missing positions even at the maximum original width", () => {
  const source = { values: Array(16384).fill(""), missing: [] };
  for (let i = 0; i < source.values.length; i += 2) source.missing.push(i);
  for (let i = 0; i < source.values.length; i++) {
    assert.equal(fieldValue(source, i), i % 2 ? "" : undefined);
  }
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

test("filters original column names, intersects changes and restores the field page", () => {
  const report = sample(1);
  report.headers = Array.from({ length: 500 }, (_, i) => "Amount " + (i + 1));
  const row = report.rows[0];
  row.changed = [7, 399, 449];
  const match = fieldPage(report, row, true, 0, "amount 450");
  assert.deepEqual(match.indexes, [449]);
  const restored = fieldPage(report, row, false, 0, "", match.current);
  assert.equal(restored.page, 8);
  assert.equal(restored.current, 449);
  assert.equal(restored.indexes.length, 52);
  const filtered = fieldPage(report, row, false, 0, "AMOUNT 4", restored.current);
  assert.equal(filtered.current, 449);
  assert.equal(filtered.count, 111);
  assert.equal(filtered.indexes.length, 64);
  assert.deepEqual(fieldPage(report, row, true, 0, "451").indexes, []);
  assert.equal(fieldPage(report, row, false, 0, "unavailable").current, undefined);
  const extra = sample();
  assert.deepEqual(fieldPage(extra, extra.rows[3], false, 0, "额外字段").indexes, [7]);
});

test("limits previews in code points without leaving a dangling high surrogate", () => {
  assert.equal(clip("甲🔍乙", 1), "甲…");
  assert.equal(clip("甲🔍乙", 2), "甲🔍…");
  assert.equal(clip("甲🔍乙", 3), "甲🔍乙");
  assert.equal(clip("甲🔍乙", 4), "甲🔍乙");
});

test("locates the same Unicode positions and markers as the desktop", () => {
  for (const { a, b, at, markers, codes } of differences) {
    const change = firstDifference(a, b);
    assert.equal(change?.position ?? null, at);
    if (change) {
      assert.deepEqual(change.sides.map(side => side.marker), markers);
      assert.deepEqual(change.sides.map(side => side.code), codes);
    }
  }
  assert.equal(firstDifference(undefined, "0"), null);
});

test("bounds excerpts at both ends of near-4 MiB values including emoji", () => {
  const prefix = "📦".repeat(1_048_510) + "文字";
  const change = firstDifference(prefix + "😀", prefix + "😃\r\n后续内容📦📦文字");
  assert.equal(change.position, 1_048_513);
  assert.equal(change.prefix, "…📦📦📦📦文字");
  assert.equal(change.sides[0].marker, "😀");
  assert.equal(change.sides[1].suffix, "··后续内容📦📦…");
});

test("supports empty results and partially filled last pages", () => {
  assert.deepEqual(pageRange(0, 0), { start: 0, end: 0, page: 0, pages: 0 });
  assert.deepEqual(pageRange(3, 0), { start: 0, end: 3, page: 1, pages: 1 });
  assert.deepEqual(pageRange(103, 100), { start: 100, end: 103, page: 3, pages: 3 });
  assert.deepEqual(pageRange(100, 99), { start: 50, end: 100, page: 2, pages: 2 });
});
