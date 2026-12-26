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
}
export interface Difference {
  kind: Kind;
  left: SourceRow | null;
  right: SourceRow | null;
  changed: number[];
  issue: string;
}
export interface Report {
  version: 1;
  headers: string[];
  keys: string[];
  scope: Scope;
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

export function parseReport(json: string): Report {
  const result = JSON.parse(json) as Report;
  if (result?.version !== 1 || !Array.isArray(result.rows) ||
      !Array.isArray(result.keys) || !Array.isArray(result.headers) ||
      !result.summary || (result.scope !== null && !kinds.includes(result.scope))) {
    throw new Error("报告版本不兼容，请使用新版行鉴重新导出。");
  }
  return result;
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

// Keep empty cells, missing fields in malformed input and absent rows distinct.
export function cell(row: SourceRow | null, index: number): string {
  if (row === null) return "—";
  const value = row.values[index];
  return value === undefined ? "缺少字段" : value === "" ? "空值" : value;
}

export function keyText(row: Difference, positions: number[]): string {
  const source = row.left ?? row.right;
  const visible = positions.slice(0, 4).map(i => clip(cell(source, i), 80));
  if (positions.length > 4) visible.push(`另 ${positions.length - 4} 项`);
  return visible.join(" / ");
}

// Never send a multi-megabyte CSV field to a single table cell in the list.
// The detail view can reveal the complete original value on demand.
export function clip(text: string, max = 130): string {
  if (text.length <= max) return text;
  const last = text.charCodeAt(max - 1);
  return text.slice(0, last >= 0xd800 && last <= 0xdbff ? max - 1 : max) + "…";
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
  const matches = (i: number) => columnLabel(report, i).toLowerCase().includes(term);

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
