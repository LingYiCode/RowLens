// Shape of the JSON object serialized by src/report.rs and crates/reconcile.
export const kinds = ["Changed", "Added", "Removed", "Conflict"] as const;
export type Kind = (typeof kinds)[number];
export type Scope = Kind | null;

export const labels = {
  Changed: "修改", Added: "新增", Removed: "删除", Conflict: "待确认",
} as const;

export interface SourceRow {
  record: number;
  values: string[];
  // Short records use empty strings as placeholders for compatibility.
  // Indices identify retained columns after reordering, never unnamed extras.
  missing?: number[];
}
export interface Difference {
  kind: Kind;
  left: SourceRow | null;
  right: SourceRow | null;
  changed: number[];
  issue: string;
}
export interface ColumnScope {
  pairs: { left: string; right: string }[];
  ignored_left: string[];
  ignored_right: string[];
  keys: string[];
}
export interface Report {
  version: 1;
  headers: string[];
  keys: string[];
  scope: Scope;
  column_scope?: ColumnScope;
  summary: {
    left_rows: number;
    right_rows: number;
    added: number;
    removed: number;
    changed: number;
    conflicts: number;
    unchanged: number;
  };
  total: number;
  rows: Difference[];
  truncated: boolean;
}

export const PAGE_SIZE = 50;
export const FIELD_PAGE_SIZE = 64;

// An invalid pairing could make an amount appear to belong to the wrong
// field. Reject it rather than silently falling back to identical names.
function validScope({ headers, keys }: Report, scope: ColumnScope) {
  if (!Array.isArray(scope?.pairs) || !scope.pairs.length || scope.pairs.length !== headers.length ||
      !Array.isArray(scope.ignored_left) || !Array.isArray(scope.ignored_right) ||
      !Array.isArray(scope.keys) || !keys.length || scope.keys.length !== keys.length) return false;
  const left = new Set<string>();
  const right = new Set<string>();
  function insert(side: Set<string>, name: string) {
    // Use the same Unicode White_Space set as Rust str::trim.
    if (typeof name !== "string" || /^\p{White_Space}*$/u.test(name) || side.has(name)) return false;
    side.add(name);
    return true;
  }
  return scope.pairs.every((pair, i) => pair?.left === headers[i] &&
    insert(left, pair.left) && insert(right, pair.right)) &&
    new Set(keys).size === keys.length &&
    keys.every((key, i) => key === scope.keys[i] && left.has(key)) &&
    scope.ignored_left.every(name => insert(left, name)) &&
    scope.ignored_right.every(name => insert(right, name));
}

function validSource(row: SourceRow | null, kind: Kind, width: number) {
  if (row === null) return true;
  if (!Array.isArray(row?.values)) return false;
  const gaps = row.missing;
  if (gaps === undefined) return true;
  // Never let inconsistent metadata suppress actual text or turn a regular
  // change into a missing field. Older reports can omit the array entirely.
  return kind === "Conflict" && Array.isArray(gaps) && gaps.length > 0 &&
    gaps.length <= width && row.values.length === width &&
    gaps.every((i, p) => Number.isInteger(i) && i >= 0 && i < width &&
      (p === 0 || i > gaps[p - 1]!) && row.values[i] === "");
}

export function parseReport(json: string): Report {
  const result = JSON.parse(json) as Report;
  if (result?.version !== 1 || !Array.isArray(result.rows) ||
      !Array.isArray(result.keys) || !Array.isArray(result.headers) ||
      !result.summary || (result.scope !== null && !kinds.includes(result.scope)) ||
      (result.column_scope !== undefined && !validScope(result, result.column_scope))) {
    throw new Error("报告版本不兼容，请使用新版行鉴重新导出。");
  }
  if (!result.rows.every(row => row && validSource(row.left, row.kind, result.headers.length) &&
      validSource(row.right, row.kind, result.headers.length))) {
    throw new Error("报告的字段数据或缺失标记无效，请重新导出。");
  }
  return result;
}

export function renamedField(report: Report, index: number) {
  const pair = report.column_scope?.pairs[index];
  return pair && pair.left !== pair.right ? pair.right : undefined;
}

export type ColumnView = "pairs" | "keys" | "renamed" | "ignored";

// These are names, never source values. Retain a single page while scanning
// in the order recorded by the comparison (key order may differ from A).
export function scopePage(scope: ColumnScope, view: ColumnView, query: string, start: number) {
  const term = query.trim().toLowerCase();
  const rows: { left?: string; right?: string; key?: number }[] = [];
  const keys = new Map(scope.keys.map((name, i) => [name, i + 1]));
  let count = 0;
  function add(left?: string, right?: string) {
    if (term && !left?.toLowerCase().includes(term) && !right?.toLowerCase().includes(term)) return;
    // Keep page one until the requested page exists. Narrowing a query can
    // otherwise leave the cursor past the end with no rows to show.
    if (count++ === start) rows.length = 0;
    if (rows.length < FIELD_PAGE_SIZE) {
      rows.push({ left, right, key: left === undefined ? undefined : keys.get(left) });
    }
  }
  if (view === "keys") {
    const matches = new Map(scope.pairs.map(pair => [pair.left, pair.right]));
    for (const key of scope.keys) add(key, matches.get(key));
  } else if (view === "ignored") {
    for (const name of scope.ignored_left) add(name);
    for (const name of scope.ignored_right) add(undefined, name);
  } else {
    for (const { left, right } of scope.pairs) {
      if (view === "pairs" || left !== right) add(left, right);
    }
  }
  return { ...pageRange(count, start < count ? start : 0, FIELD_PAGE_SIZE), count, rows };
}

export function pageRange(count: number, selected: number, size = PAGE_SIZE) {
  const start = Math.max(0, Math.floor(Math.min(count - 1, selected) / size) * size);
  const end = Math.min(start + size, count);
  const page = count > 0 ? start / size + 1 : 0;
  const pages = Math.ceil(count / size);
  return { start, end, page, pages };
}

export function keyPositions(report: Report): number[] {
  const columnByName = new Map<string, number>();
  for (const name of report.keys) columnByName.set(name, -1);
  report.headers.forEach((name, i) => {
    if (columnByName.has(name)) columnByName.set(name, i);
  });
  return report.keys.map(name => columnByName.get(name) ?? -1);
}

// Only an empty placeholder can be missing. Use the existing sorted list
// directly, even when a 16,384-column record contains just one field.
export function fieldValue(row: SourceRow | null, index: number): string | undefined {
  const value = row?.values[index];
  const gaps = row?.missing;
  if (value !== "" || !gaps) return value;
  let low = 0, high = gaps.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (gaps[middle]! < index) low = middle + 1;
    else high = middle;
  }
  return gaps[low] === index ? undefined : value;
}

export const cellLabels = { absent: "—", missing: "缺少字段", empty: "空值" } as const;
export type CellState = keyof typeof cellLabels;

// Carry state separately. A literal source value may equal a label.
export function displayCell(row: SourceRow | null, index: number) {
  const value = fieldValue(row, index);
  if (value) return { text: value, state: null };
  const state: CellState = row === null ? "absent" : value === undefined ? "missing" : "empty";
  return { text: cellLabels[state], state };
}

export function cell(row: SourceRow | null, index: number): string {
  return displayCell(row, index).text;
}

export function keyParts(row: Difference, positions: number[]) {
  const source = row.left ?? row.right;
  const visible = positions.slice(0, 4).map(i => {
    const { text, state } = displayCell(source, i);
    return { text: clip(text, 80), state };
  });
  return { visible, more: positions.length - visible.length };
}

export function keyText(row: Difference, positions: number[]): string {
  const { visible, more } = keyParts(row, positions);
  const labels = visible.map(item => item.text);
  if (more) labels.push("另 " + more + " 项");
  return labels.join(" / ");
}

// Count code points while keeping the amount of text laid out bounded. The
// start offset is internal to JS strings and always on a scalar boundary.
export function clip(text: string, max = 130, start = 0): string {
  if (text.length - start <= max) return text.slice(start);
  let end = start;
  while (end < text.length && max-- > 0) end += text.codePointAt(end)! > 0xffff ? 2 : 1;
  return text.slice(start, end) + (end < text.length ? "…" : "");
}

const directionControl = /[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/u;
const control = /[\u0000-\u001f\u007f-\u009f]/u;
const special = new Map([
  [" ", "空格"], ["\t", "制表 TAB"], ["\n", "换行 LF"], ["\r", "回车 CR"],
  ["\u00a0", "不换行空格"], ["\u00ad", "软连字符"], ["\u3000", "全角空格"],
  ["\u200b", "零宽空格"], ["\u200c", "零宽非连接符"], ["\u200d", "零宽连接符"],
  ["\u2060", "单词连接符"], ["\ufeff", "BOM"],
]);

function marker(c: string) {
  if (special.has(c)) return special.get(c)!;
  if (/[\ufe00-\ufe0f\u{e0100}-\u{e01ef}]/u.test(c)) return "变体选择符";
  if (/[\u0300-\u036f]/u.test(c)) return "组合符";
  if (directionControl.test(c)) return "方向控制符";
  if (control.test(c)) return "控制符";
  return /\p{White_Space}/u.test(c) ? "空白符" : c;
}

// Only pass bounded fragments here. Prevent a control in the surrounding
// text from displacing the marker or reversing the displayed code.
function context(fragment: string) {
  return fragment.replace(/./gsu, c =>
    control.test(c) || directionControl.test(c) || c === "\u2028" || c === "\u2029" ? "·" : c);
}

function excerpt(value: string, offset: number) {
  const code = value.codePointAt(offset);
  if (code === undefined) return { marker: offset ? "字段结束" : "空值", code: "", suffix: "" };
  const c = String.fromCodePoint(code);
  return {
    marker: marker(c), code: "U+" + code.toString(16).toUpperCase().padStart(4, "0"),
    suffix: context(clip(value, 8, offset + c.length)),
  };
}

// Invoked only when opening a comparison. Avoid copying the common prefix
// or building a per-character index even when the difference is at the end.
export function firstDifference(a?: string | null, b?: string | null) {
  if (a == null || b == null) return null;
  let i = 0;
  let position = 1;
  while (i < a.length && i < b.length) {
    const code = a.codePointAt(i)!;
    if (code !== b.codePointAt(i)) break;
    i += code > 0xffff ? 2 : 1;
    position++;
  }
  if (i === a.length && i === b.length) return null;
  let from = i;
  for (let n = 0; from && n < 6; n++) {
    const last = a.charCodeAt(--from);
    if (from && last >= 0xdc00 && last <= 0xdfff) from--;
  }
  const prefix = (from ? "…" : "") + context(a.slice(from, i));
  return { position, prefix, sides: [excerpt(a, i), excerpt(b, i)] };
}

export function columnLabel(report: Report, index: number): string {
  return report.headers[index] ?? `额外字段 ${index - report.headers.length + 1}`;
}

// Keep at most one page of indexes even for extremely wide records. The
// anchor is an original column number, independent of either display filter.
export function fieldPage(
  report: Report, row: Difference, changedOnly: boolean, start = 0, name = "", anchor?: number,
) {
  const changes = changedOnly && row.kind === "Changed" ? row.changed : undefined;
  const width = Math.max(report.headers.length, row.left?.values.length ?? 0, row.right?.values.length ?? 0);
  const size = changes?.length ?? width;
  const term = name.trim().toLowerCase();
  const indexAt = (i: number) => changes ? changes[i]! : i;
  const matches = (i: number) => columnLabel(report, i).toLowerCase().includes(term) ||
    renamedField(report, i)?.toLowerCase().includes(term);

  let count = size;
  let target = anchor ?? start;
  if (term || (changes && anchor !== undefined)) {
    count = 0;
    if (anchor !== undefined) target = 0;
    for (let i = 0; i < size; i++) {
      const index = indexAt(i);
      if (term && !matches(index)) continue;
      if (anchor !== undefined && index < anchor) target++;
      count++;
    }
  }
  target = Math.min(count - 1, target);
  const range = pageRange(count, target, FIELD_PAGE_SIZE);
  const indexes: number[] = [];
  if (term) {
    for (let i = 0, found = 0; i < size && found < range.end; i++) {
      const index = indexAt(i);
      if (matches(index) && found++ >= range.start) indexes.push(index);
    }
  } else {
    for (let i = range.start; i < range.end; i++) indexes.push(indexAt(i));
  }
  return { ...range, count, indexes, current: indexes[target - range.start] };
}

function searchableText(row: Difference): string {
  const fields: string[] = [row.issue];
  for (const source of [row.left, row.right]) {
    if (source) {
      fields.push(String(source.record));
      for (const value of source.values) fields.push(value);
    }
  }
  return fields.join("\n").toLowerCase();
}

// Build search text only on the first nonempty query. Scopes and result maps
// refer to the embedded rows, never to records omitted from a limited report.
export function createFilter(report: Report) {
  const text = new Array<string>(report.rows.length);
  return (scope: Scope, query: string, anchor?: Difference) => {
    const terms = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
    const counts = { Changed: 0, Added: 0, Removed: 0, Conflict: 0 };
    const matches: Difference[] = [];
    let all = 0;
    let reachedAnchor = !anchor;
    let selected = -1;
    report.rows.forEach((row, index) => {
      // Duplicate keys can even have identical values. Follow the exact source
      // row, or the first match after it, wrapping once at the end.
      if (row === anchor) reachedAnchor = true;
      if (terms.length > 0) {
        const haystack = text[index] ??= searchableText(row);
        if (!terms.every(term => haystack.includes(term))) return;
      }
      all++;
      counts[row.kind]++;
      if (scope !== null && scope !== row.kind) return;
      if (reachedAnchor && selected < 0) selected = matches.length;
      matches.push(row);
    });
    return { matches, counts, all, selected: Math.max(0, selected) };
  };
}
