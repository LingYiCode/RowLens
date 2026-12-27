import {
  type ColumnScope, type ColumnView, type Difference, type Kind, type Report, type Scope, type SourceRow,
  type CellState, FIELD_PAGE_SIZE, PAGE_SIZE, cellLabels, clip, columnLabel, createFilter, displayCell,
  fieldPage, fieldValue, firstDifference, keyParts, keyPositions, kinds, labels, pageRange, parseReport, renamedField, scopePage,
} from "./model.ts";

const paths = {
  system: "M6 4h12q3 0 3 3v7q0 3-3 3H6q-3 0-3-3V7q0-3 3-3ZM12 17v4m-4 0h8",
  light: "M16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.4 1.4m11.2 11.2L19 19M5 19l1.4-1.4M17.6 6.4 19 5",
  dark: "M20.6 15A9 9 0 0 1 9 3.4a9 9 0 1 0 11.6 11.6Z",
  search: "M17 17l5 5M19 11a8 8 0 1 1-16 0 8 8 0 0 1 16 0Z",
  all: "M6 3h12q3 0 3 3v12q0 3-3 3H6q-3 0-3-3V6q0-3 3-3ZM3 9h18M3 15h18",
  columns: "M6 4h12q3 0 3 3v10q0 3-3 3H6q-3 0-3-3V7q0-3 3-3ZM9 4v16M15 4v16",
  lock: "M7 10h10q2 0 2 2v7q0 2-2 2H7q-2 0-2-2v-7q0-2 2-2ZM8 10V7a4 4 0 0 1 8 0v3M12 15v2",
  help: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM9.5 9a2.6 2.6 0 1 1 4 2.4c-1 .7-1.5.9-1.5 2.3M12 17h.01",
  close: "m6 6 12 12M18 6 6 18",
  left: "m14 5-7 7 7 7",
  right: "m10 5 7 7-7 7",
  up: "m5 15 7-7 7 7",
  down: "m5 9 7 7 7-7",
  both: "m6 9 6-6 6 6M6 15l6 6 6-6",
  check: "m6 12 4 4 8-8",
  arrow: "M4 12h16m-6-6 6 6-6 6",
  key: "M12 8a5 5 0 1 1-1-3 5 5 0 0 1 1 3Zm-1 3 10 10m-4-4 3-3",
  Changed: "M13 20h8M4.5 14.5 15.2 3.8a3 3 0 0 1 4.2 4.2L8.7 18.7 3 20.2zM13.8 5.2 18 9.4",
  Added: "M4 12h16M12 4v16",
  Removed: "M4 12h16",
  Conflict: "M21.5 12a9.5 9.5 0 1 1-19 0 9.5 9.5 0 0 1 19 0ZM12 7.5v5M12 16.5h.01",
};

function el<K extends keyof HTMLElementTagNameMap>(name: K, cls = "", text?: string) {
  const node = document.createElement(name);
  if (cls) node.className = cls;
  if (text !== undefined) node.textContent = text;
  return node;
}

function icon(name: keyof typeof paths) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", paths[name]);
  svg.append(path);
  return svg;
}

function badge(kind: Kind) {
  const tag = el("span", "badge " + kind);
  tag.append(icon(kind), labels[kind]);
  return tag;
}

function get<T extends HTMLElement = HTMLElement>(selector: string) {
  const node = document.querySelector<T>(selector);
  if (!node) throw new Error("缺少报告组件");
  return node;
}

function text(selector: string, value: string) {
  get(selector).textContent = value;
}

const formatter = new Intl.NumberFormat("zh-CN");
const num = formatter.format;
const button = (id: string) => get<HTMLButtonElement>("#" + id);
const mobile = window.matchMedia("(max-width: 840px)");
const prefersDark = window.matchMedia("(prefers-color-scheme: dark)");
const appearanceKey = "rowlens-appearance";
type Appearance = "system" | "light" | "dark";

function readAppearance(): Appearance {
  try {
    const stored = localStorage.getItem(appearanceKey);
    if (stored === "light" || stored === "dark") return stored;
  } catch { /* Local files may have no storage permission. */ }
  return "system";
}

let appearance = readAppearance();

function applyAppearance() {
  const root = document.documentElement;
  const theme = appearance === "system" ? (prefersDark.matches ? "dark" : "light") : appearance;
  if (root.dataset.theme === theme) return;
  if (root.dataset.theme) {
    // Keep hover transitions from briefly mixing foreground and background palettes.
    root.classList.add("changing-theme");
    requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("changing-theme")));
  }
  root.dataset.theme = theme;
}

function appearanceControl() {
  const control = get<HTMLSelectElement>("#appearance");
  const sync = () => {
    control.value = appearance;
    control.title = "报告外观 · " + control.selectedOptions[0]!.text;
    get("#appearance-icon").replaceChildren(icon(appearance));
  };
  sync();
  control.onchange = () => {
    appearance = control.value as Appearance;
    applyAppearance();
    sync();
    try {
      if (appearance === "system") localStorage.removeItem(appearanceKey);
      else localStorage.setItem(appearanceKey, appearance);
    } catch { /* Keep this document's in-memory preference. */ }
  };
}

// A state is not a string from the input. Give it a separate visual and
// accessible identity, including when a real value says "空值" or "缺少字段".
function stateLabel(state: CellState) {
  const label = el("span", "field-state " + state, cellLabels[state]);
  label.title = state === "absent" ? "无对应记录" :
    state === "missing" ? "这条来源记录中没有此字段" : "字段存在，内容为空";
  label.setAttribute("role", "note");
  label.setAttribute("aria-label", label.title);
  return label;
}

function keyLabel(row: Difference, keys: number[]) {
  const { visible, more } = keyParts(row, keys);
  const key = document.createDocumentFragment();
  visible.forEach(({ text, state }, i) => {
    if (i) key.append(" / ");
    key.append(state ? stateLabel(state) : text);
  });
  if (more) key.append(" / 另 " + more + " 项");
  return key;
}

function previewValue(row: SourceRow | null, index: number) {
  const { state, text } = displayCell(row, index);
  return state ? stateLabel(state) : clip(text);
}

function summaryText(row: Difference, report: Report, nonKey: number): HTMLElement {
  const summary = el("span", "preview");
  if (row.kind === "Conflict") {
    // Duplicate keys are indistinguishable in the list without their source.
    const source = row.left ? `原表 #${row.left.record}` : `新表 #${row.right?.record}`;
    summary.textContent = `${source} · ${clip(row.issue || "需要核对来源记录")}`;
  } else if (row.kind === "Changed") {
    summary.classList.add("comparison");
    const first = row.changed[0]!;
    const before = el("span", "old"), after = el("span", "new");
    before.append(previewValue(row.left, first));
    after.append(previewValue(row.right, first));
    summary.append(el("span", "name", clip(columnLabel(report, first), 36)), before, icon("arrow"), after);
    if (row.changed.length > 1) summary.append(el("small", "", "另 " + (row.changed.length - 1) + " 列"));
  } else {
    const record = row.left ?? row.right;
    summary.append(nonKey >= 0 ? previewValue(record, nonKey) :
      (row.left ? "仅原表" : "仅新表") + " #" + record?.record);
  }
  return summary;
}

function appendText(container: HTMLElement, raw: string, label: string, hint?: HTMLElement) {
  const preview = container.tagName === "TH" ? 48 : 160;
  const snippet = clip(raw, preview);
  const value = el("bdi", "value", snippet);
  container.append(value);
  if (snippet !== raw) {
    if (hint) hint.textContent = "仅预览前 " + preview + " 位";
    const expand = el("button", "expand", "展开全文");
    expand.setAttribute("aria-expanded", "false");
    expand.onclick = () => {
      const open = expand.getAttribute("aria-expanded") === "false";
      // Defer the cost of laying out an unusually large value until requested.
      if (open) {
        const area = el("textarea", "raw");
        area.readOnly = true;
        area.setAttribute("aria-label", label);
        area.value = raw;
        value.replaceWith(area);
      } else {
        container.querySelector("textarea")?.replaceWith(value);
      }
      expand.setAttribute("aria-expanded", String(open));
      expand.textContent = open ? "收起" : "展开全文";
      if (hint) hint.hidden = open;
    };
    container.append(expand);
  } else if (!raw.trim()) {
    container.append(el("small", "whitespace", `${raw.length} 个空白字符`));
  }
}

function renderValue(row: SourceRow | null, index: number) {
  const td = el("td");
  const { state, text } = displayCell(row, index);
  if (state) td.append(stateLabel(state));
  else appendText(td, text, "字段原文");
  return td;
}

function appendAlias(container: HTMLElement, alias?: string) {
  if (alias === undefined) return;
  const line = el("div", "alias");
  line.append(icon("arrow"), el("span", "sr-only", "新表列名 "));
  appendText(line, alias, "新表列名原文");
  container.append(line);
}

function columnScope(scope: ColumnScope) {
  const dialog = get<HTMLDialogElement>("#column-scope");
  const open = button("scope-open");
  const view = get<HTMLSelectElement>("#scope-view");
  const search = get<HTMLInputElement>("#scope-query");
  const table = get(".scope-table");
  const list = get("#scope-list");
  const hint = get("#scope-hint");
  const prev = button("scope-prev");
  const next = button("scope-next");
  const renamed = scope.pairs.reduce((n, p) => n + Number(p.left !== p.right), 0);
  const summary = `保留 ${num(scope.pairs.length)} 对 · 异名 ${num(renamed)} 对 · 排除 A ${num(scope.ignored_left.length)} 列 / B ${num(scope.ignored_right.length)} 列`;
  text("#scope-summary", summary);
  text("#scope-count", num(scope.pairs.length) + " 对");
  open.title = summary + " (Ctrl / Cmd + Shift + M)";
  open.hidden = get("#scope-help").hidden = false;
  get(".top").classList.add("scoped");
  let composing = false;
  let offset = 0;
  let opener: HTMLElement = open;

  function scrollHint() {
    const bottom = table.scrollHeight - table.clientHeight;
    hint.hidden = bottom < 2;
    if (hint.hidden) return;
    const direction = table.scrollTop < 1 ? "down" : table.scrollTop >= bottom - 1 ? "up" : "both";
    if (hint.dataset.direction === direction) return;
    hint.dataset.direction = direction;
    const message = { down: "向下滚动", up: "向上滚动", both: "上下滚动" };
    hint.replaceChildren(icon(direction), message[direction]);
  }
  const resize = new ResizeObserver(scrollHint);
  resize.observe(table);
  resize.observe(list);
  table.onscroll = scrollHint;

  function render(start = 0) {
    const page = scopePage(scope, view.value as ColumnView, search.value, start);
    offset = page.start;
    button("scope-clear").hidden = !search.value;
    const contents = document.createDocumentFragment();
    for (const { left, right, key } of page.rows) {
      const row = el("tr");
      const excluded = left === undefined || right === undefined;
      const tag = excluded ? "已排除" : key ? `键 ${num(key)}` : left === right ? "同名" : "异名";
      const label = el("th", key ? "scope-key" : excluded ? "scope-omit" : "", tag);
      label.scope = "row";
      row.append(label);
      for (const [name, source] of [[left, "原表"], [right, "新表"]] as const) {
        const cell = el("td");
        if (name === undefined) cell.append(el("span", "absent", "—"));
        else appendText(cell, name, source + "列名原文");
        row.append(cell);
      }
      contents.append(row);
    }
    if (!page.count) {
      const empty = el("td", "no-fields", search.value.trim() ? "没有匹配的列名" : "此范围没有列");
      empty.colSpan = 3;
      const row = el("tr");
      row.append(empty);
      contents.append(row);
    }
    list.replaceChildren(contents);
    table.scrollTop = 0;
    const count = num(page.count) + " 项";
    text("#scope-range", page.pages > 1 ? `${num(page.start + 1)}–${num(page.end)} / ${count}` : "共 " + count);
    const active = document.activeElement;
    prev.hidden = next.hidden = page.pages <= 1;
    prev.disabled = page.start === 0;
    next.disabled = page.end === page.count;
    if (active === prev && prev.disabled) next.focus();
    if (active === next && next.disabled) prev.focus();
  }
  const clear = () => { search.value = ""; search.focus(); render(); };
  const close = () => {
    dialog.close();
    list.replaceChildren();
    opener.focus({ preventScroll: true });
  };
  open.onclick = () => {
    opener = document.activeElement instanceof HTMLElement && document.activeElement !== document.body
      ? document.activeElement : open;
    view.value = "pairs";
    search.value = "";
    render();
    dialog.showModal();
    if (!mobile.matches) search.focus();
  };
  view.onchange = () => render();
  prev.onclick = () => render(offset - FIELD_PAGE_SIZE);
  next.onclick = () => render(offset + FIELD_PAGE_SIZE);
  button("scope-close").onclick = close;
  button("scope-clear").onclick = clear;
  search.addEventListener("compositionstart", () => { composing = true; });
  search.addEventListener("compositionend", () => { composing = false; render(); });
  search.oninput = e => {
    if (!composing && !(e instanceof InputEvent && e.isComposing)) render();
  };
  dialog.oncancel = e => {
    e.preventDefault();
    if (composing) return;
    if (search.value) clear();
    else close();
  };
  dialog.onkeydown = e => {
    if (composing || e.isComposing || e.keyCode === 229 || e.altKey || e.target instanceof HTMLTextAreaElement) return;
    if (e.ctrlKey || e.metaKey) {
      if (e.key.toLowerCase() === "f") { e.preventDefault(); search.focus(); search.select(); }
    } else if (e.target === search && e.key === "Escape" && search.value) {
      e.preventDefault();
      clear();
    } else if (e.target === search && e.key === "Enter") {
      e.preventDefault();
      table.focus();
    } else if (e.target !== view && !table.contains(e.target as Node) && (e.key === "PageDown" || e.key === "PageUp")) {
      e.preventDefault();
      (e.key === "PageDown" ? next : prev).click();
    }
  };
}

function start(report: Report) {
  const filter = createFilter(report);
  const keys = keyPositions(report);
  const keySet = new Set(keys);
  const nonKey = report.headers.findIndex((_, i) => !keySet.has(i));
  const query = get<HTMLInputElement>("#query");
  const records = get("#records");
  const fields = get("#fields");
  const columns = get(".columns");
  const fieldHeader = get(".columns thead th");
  const fieldQuery = get<HTMLInputElement>("#field-query");
  const fieldFind = get("#field-find");
  const pages = get<HTMLSelectElement>("#pages");
  const changesOnly = get<HTMLInputElement>("#changes-only");
  const inspector = get("#inspector");
  const sheet = get<HTMLDialogElement>("#sheet");
  const guide = get<HTMLDialogElement>("#guide");
  const difference = get<HTMLDialogElement>("#difference");
  const scopeDialog = get<HTMLDialogElement>("#column-scope");
  if (report.column_scope) columnScope(report.column_scope);
  const nav = get("#filters");
  const categories = new Map<Scope, HTMLButtonElement>();
  let scope = report.scope;
  let matches: Difference[] = [];
  let selected = 0;
  let anchor: Difference | undefined;
  let appliedQuery = "";
  let fieldName = "";
  let composing = false;
  let columnStart = 0;
  let columnAnchor: number | undefined;
  let fieldCount = 0;

  text("#before", num(report.summary.left_rows));
  text("#after", num(report.summary.right_rows));
  text("#same", num(report.summary.unchanged));
  text("#key-heading", clip(report.keys.slice(0, 3).join(" / "), 100) + (report.keys.length > 3 ? " …" : ""));
  if (report.truncated || report.scope !== null) {
    const note = get("#notice");
    const subject = report.scope === null ? "全部差异" : `「${labels[report.scope]}」`;
    note.textContent = report.truncated
      ? `${subject}共 ${num(report.total)} 条，本报告仅收录前 ${num(report.rows.length)} 条。搜索限于收录内容，完整记录请在行鉴中导出 CSV。`
      : `本报告只收录${subject}记录，共 ${num(report.total)} 条。`;
    note.classList.toggle("truncated", report.truncated);
    note.hidden = false;
  }

  const choices: Scope[] = report.scope ? [report.scope] : [null, ...kinds];
  for (const kind of choices) {
    const tab = el("button", "category " + (kind ?? "all"));
    tab.append(icon(kind ?? "all"), kind ? labels[kind] : "全部差异", el("span", "count"));
    tab.onclick = () => {
      scope = kind;
      refresh();
    };
    categories.set(kind, tab);
    nav.append(tab);
  }

  function visibleColumn() {
    const top = fieldHeader.getBoundingClientRect().bottom;
    if (columns.clientHeight) {
      for (const tr of fields.querySelectorAll("tr[data-column]")) {
        if (tr.getBoundingClientRect().bottom > top + 1) return Number(tr.getAttribute("data-column"));
      }
    }
    return columnAnchor;
  }

  function alignColumn() {
    if (columnAnchor === undefined || !columns.clientHeight) return;
    const tr = fields.querySelector(`tr[data-column="${columnAnchor}"]`);
    if (tr) columns.scrollTop += tr.getBoundingClientRect().top - fieldHeader.getBoundingClientRect().bottom;
  }

  function showSheet() {
    if (!sheet.open) {
      sheet.showModal();
      alignColumn();
    }
  }

  function compareField(index: number, a: string, b: string, trigger: HTMLButtonElement) {
    const change = firstDifference(a, b);
    if (!change) return;
    const opener = document.activeElement === fieldQuery ? fieldQuery : trigger;
    const name = get("#difference-name");
    const context = get("#difference-context");
    const values = get("#difference-values");
    appendText(name, columnLabel(report, index), "原表列名原文");
    appendAlias(name, renamedField(report, index));
    text("#difference-position", "第 " + num(change.position) + " 位");
    change.sides.forEach(({ marker, code, suffix }, side) => {
      const source = side ? "新表" : "原表";
      const tone = side ? "after" : "before";
      const line = el("div", "excerpt");
      const phrase = el("div");
      phrase.append(el("bdi", "", change.prefix), el("mark", tone, marker), el("bdi", "", suffix));
      line.append(el("span", tone, source), phrase, el("code", "", code));
      context.append(line);

      const heading = el("div", "source");
      const hint = el("small");
      heading.append(el("strong", tone, (side ? "B　" : "A　") + source), hint);
      const value = el("div", "source-value");
      const raw = side ? b : a;
      if (raw) appendText(value, raw, source + "原文", hint);
      else value.append(stateLabel("empty"));
      values.append(heading, value);
    });
    const close = () => {
      difference.close();
      // Release any expanded textareas and restore the field even if the
      // viewport crossed the mobile breakpoint while the dialog was open.
      name.replaceChildren();
      context.replaceChildren();
      values.replaceChildren();
      if (mobile.matches) showSheet();
      opener.focus({ preventScroll: true });
    };
    difference.oncancel = e => { e.preventDefault(); close(); };
    get("#difference header button").onclick = close;
    difference.showModal();
    difference.scrollTop = 0;
  }

  function renderFields(page?: number) {
    const row = matches[selected]!;
    const range = fieldPage(report, row, changesOnly.checked, page ?? 0, fieldName,
      page === undefined ? visibleColumn() : undefined);
    columnStart = range.start;
    fieldCount = range.count;
    columnAnchor = range.current ?? columnAnchor;
    const visible = new Set(range.indexes);
    const changed = new Set(row.changed.filter(i => visible.has(i)));
    const fragment = document.createDocumentFragment();
    for (const i of range.indexes) {
      const tr = el("tr", changed.has(i) ? "modified" : "");
      tr.dataset.column = String(i);
      const label = columnLabel(report, i);
      const name = el("th");
      name.scope = "row";
      if (keySet.has(i)) {
        const key = el("span", "key-symbol");
        key.title = "主键";
        key.append(icon("key"), el("span", "sr-only", "主键 "));
        name.append(key);
      }
      const a = fieldValue(row.left, i);
      const b = fieldValue(row.right, i);
      if (changed.has(i) && a !== undefined && b !== undefined) {
        const open = el("button", "compare");
        const short = label.length <= 48;
        if (!short) appendText(name, label, "字段名原文");
        open.append(el("bdi", "value", short ? label : "定位差异"), icon("right"));
        open.title = "查看首处不同";
        open.setAttribute("aria-label", "已修改 " + clip(label, 48) + "，查看首处不同");
        open.setAttribute("aria-haspopup", "dialog");
        open.onclick = () => compareField(i, a, b, open);
        name.append(open);
      } else if (i >= report.headers.length) {
        const extra = el("span", "field-state extra", label);
        extra.title = "超出来源表头的字段，按出现顺序编号";
        name.append(extra);
      } else appendText(name, label, "字段名原文");
      appendAlias(name, renamedField(report, i));
      tr.append(name, renderValue(row.left, i), renderValue(row.right, i));
      fragment.append(tr);
    }
    if (!range.count) {
      const hidden = changesOnly.checked && row.kind === "Changed"
        && fieldPage(report, row, false, 0, fieldName).count > 0;
      const message = el("td", "no-fields");
      message.colSpan = 3;
      const clear = el("button", "subtle", hidden ? "显示未变化的列" : "清空字段筛选");
      clear.onclick = () => {
        if (hidden) changesOnly.checked = false;
        else fieldName = fieldQuery.value = "";
        renderFields();
        fieldQuery.focus();
      };
      message.append(hidden ? "匹配的字段没有变化" : "没有匹配的字段名", clear);
      const tr = el("tr");
      tr.append(message);
      fragment.append(tr);
    }
    fields.replaceChildren(fragment);
    get("#field-pages").hidden = range.pages <= 1;
    text("#field-range", `字段 ${num(range.start + 1)}–${num(range.end)} / ${num(range.count)}`);
    button("field-prev").disabled = range.start === 0;
    button("field-next").disabled = range.end === range.count;
    describeFields(row);
    alignColumn();
  }

  function describeFields(row: Difference) {
    const filtered = row.kind === "Changed" && changesOnly.checked;
    const partial = filtered || !!fieldName.trim() || !get("#field-pages").hidden;
    const explanation = {
      Added: "仅在新表中出现", Removed: "仅在原表中出现",
      Changed: `${num(row.changed.length)} 个字段有变化`, Conflict: "此记录未自动配对",
    };
    const label = fieldName.trim() ? `匹配 ${num(fieldCount)} 列` : explanation[row.kind];
    text("#field-count", partial && appliedQuery.trim() ? `${num(fieldCount)} 列 · 全文搜索含隐藏列` : label);
  }

  function renderDetail() {
    const row = matches[selected];
    button("previous").disabled = selected === 0;
    button("next").disabled = selected >= matches.length - 1;
    const position = `${num(row ? selected + 1 : 0)} / ${num(matches.length)}`;
    text("#position", row ? position : "");
    text("#hit", position);
    button("find-prev").disabled = button("find-next").disabled = matches.length < 2;
    get("#placeholder").hidden = !!row;
    get("#detail").hidden = !row;
    button("field-open").disabled = !row;
    fieldQuery.disabled = button("field-clear").disabled = !row;
    if (!row) return;
    // Keep the field page, scroll position and expanded values when filtering
    // to the same record, even across an empty intermediate search.
    if (row === anchor) {
      describeFields(row);
      return;
    }
    anchor = row;

    get("#kind").replaceChildren(badge(row.kind));
    get("#key-value").replaceChildren(keyLabel(row, keys));
    get("#issue").hidden = !row.issue;
    text("#issue", clip(row.issue, 1024));
    text("#from", row.left ? `#${num(row.left.record)}` : "无对应记录");
    text("#to", row.right ? `#${num(row.right.record)}` : "无对应记录");
    get("#changes-filter").hidden = row.kind !== "Changed";
    renderFields();
  }

  function updateSelection(focus: boolean) {
    for (const node of records.querySelectorAll("button")) {
      const active = Number(node.dataset.index) === selected;
      node.setAttribute("aria-pressed", String(active));
      node.tabIndex = active ? 0 : -1;
      if (active) {
        if (focus && !sheet.open) node.focus({ preventScroll: true });
        node.scrollIntoView({ block: "nearest" });
      }
    }
    renderDetail();
  }

  function renderPage(focus = false) {
    const range = pageRange(matches.length, selected);
    records.hidden = matches.length === 0;
    get("#empty").hidden = !records.hidden;
    if (records.hidden) {
      const noData = report.rows.length === 0;
      text("#empty h3", noData ? "没有待审阅的差异" : "没有符合条件的记录");
      text("#empty p", noData ? "本次导出范围内没有差异记录。" : "换个关键词或清空筛选试试。");
      button("reset").hidden = noData;
    }
    const fragment = document.createDocumentFragment();
    for (let i = range.start; i < range.end; i++) {
      const row = matches[i]!;
      const line = el("button", "data-row list-grid");
      line.dataset.index = String(i);
      const key = el("bdi", "id");
      key.append(keyLabel(row, keys));
      line.append(badge(row.kind), key, summaryText(row, report, nonKey));
      line.onclick = () => {
        selected = i;
        updateSelection(false);
        if (mobile.matches) showSheet();
      };
      fragment.append(line);
    }
    records.replaceChildren(fragment);
    records.scrollTop = 0;
    text("#range", range.end ? `${num(range.start + 1)}–${num(range.end)} ` : "0 条");
    if (range.end) get("#range").append(el("span", "", `共 ${num(matches.length)} 条`));
    pages.replaceChildren();
    for (let page = 1; page <= range.pages; page++) {
      pages.add(new Option(`${page} / ${range.pages}`, String(page)));
    }
    if (range.pages) pages.value = String(range.page);
    get(".pages").hidden = !range.pages;
    button("prev-page").disabled = range.page <= 1;
    button("next-page").disabled = range.page >= range.pages;
    pages.disabled = range.pages < 2;
    updateSelection(focus);
  }

  function refresh(focus = false) {
    appliedQuery = query.value;
    const result = filter(scope, appliedQuery, anchor);
    matches = result.matches;
    selected = result.selected;
    for (const [kind, tab] of categories) {
      tab.setAttribute("aria-pressed", String(scope === kind));
      tab.querySelector(".count")!.textContent = num(kind ? result.counts[kind] : result.all);
    }
    get("#find").hidden = !appliedQuery;
    get(".search kbd").hidden = !!appliedQuery;
    get(".toolbar").classList.toggle("searching", !!appliedQuery);
    inspector.classList.toggle("has-query", !!appliedQuery);
    text("#matched", num(matches.length) + " 条");
    renderPage(focus);
  }

  function move(to: number, focus = false) {
    if (!matches.length) return;
    const oldPage = Math.floor(selected / PAGE_SIZE);
    selected = Math.max(0, Math.min(matches.length - 1, to));
    if (oldPage === Math.floor(selected / PAGE_SIZE)) updateSelection(focus);
    else renderPage(focus);
  }
  const page = (delta: number) => (Math.floor(selected / PAGE_SIZE) + delta) * PAGE_SIZE;
  function findStep(delta: number) {
    if (matches.length > 1) {
      move((selected + delta + matches.length) % matches.length, records.contains(document.activeElement));
    }
  }
  button("find-prev").onclick = () => findStep(-1);
  button("find-next").onclick = () => findStep(1);
  button("previous").onclick = () => move(selected - 1);
  button("next").onclick = () => move(selected + 1);
  button("prev-page").onclick = () => move(page(-1));
  button("next-page").onclick = () => move(page(1));
  pages.onchange = () => move((Number(pages.value) - 1) * PAGE_SIZE);
  changesOnly.onchange = () => renderFields();
  button("field-prev").onclick = () => renderFields(columnStart - FIELD_PAGE_SIZE);
  button("field-next").onclick = () => renderFields(columnStart + FIELD_PAGE_SIZE);
  function fieldSearch(open: boolean) {
    if (open && mobile.matches) showSheet();
    inspector.classList.toggle("filtering", open);
    fieldFind.hidden = !open;
    button("field-open").hidden = open;
    if (open) {
      fieldQuery.focus();
      fieldQuery.select();
    } else {
      fieldName = fieldQuery.value = "";
      renderFields();
      if (fieldFind.contains(document.activeElement) || document.activeElement === document.body) {
        button("field-open").focus();
      }
    }
  }
  button("field-open").onclick = () => fieldSearch(true);
  button("field-clear").onclick = () => fieldSearch(false);
  function closeSheet() {
    columnAnchor = visibleColumn();
    sheet.close();
    // Restore the current row synchronously. A later close event can arrive
    // after the user has already moved to search or opened another dialog.
    records.querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus({ preventScroll: true });
  }
  button("back").onclick = closeSheet;
  sheet.oncancel = event => {
    event.preventDefault();
    closeSheet();
  };
  button("help").onclick = () => guide.showModal();
  get("#guide button").onclick = () => guide.close();
  button("reset").onclick = () => {
    scope = report.scope;
    query.value = "";
    query.focus();
    refresh();
  };
  button("clear").onclick = () => { query.value = ""; query.focus(); refresh(); };
  function onEdit(input: HTMLInputElement, apply: () => void) {
    input.addEventListener("compositionstart", () => { composing = true; });
    input.addEventListener("compositionend", () => { composing = false; apply(); });
    input.addEventListener("input", e => {
      if (!composing && !(e instanceof InputEvent && e.isComposing)) apply();
    });
  }
  onEdit(query, () => { if (query.value !== appliedQuery) refresh(); });
  onEdit(fieldQuery, () => {
    if (fieldName !== fieldQuery.value) {
      fieldName = fieldQuery.value;
      renderFields();
    }
  });

  document.addEventListener("keydown", e => {
    if (composing || e.isComposing || e.keyCode === 229 || e.altKey || guide.open || difference.open || scopeDialog.open) return;
    if (e.target instanceof HTMLTextAreaElement ||
        (e.target instanceof HTMLSelectElement && !e.ctrlKey && !e.metaKey)) return;
    if (e.metaKey || e.ctrlKey) {
      if (report.column_scope && e.shiftKey && e.key.toLowerCase() === "m") {
        e.preventDefault();
        button("scope-open").click();
      } else if (e.target === fieldQuery && e.key === "Enter" && fieldCount === 1) {
        e.preventDefault();
        fields.querySelector<HTMLButtonElement>(".compare")?.click();
      } else if (e.shiftKey && e.key.toLowerCase() === "f" && matches.length) {
        e.preventDefault();
        fieldSearch(true);
      } else if (!sheet.open && !e.shiftKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        query.focus();
        query.select();
      }
      return;
    }
    if (e.key === "Escape" && !fieldFind.hidden && e.target !== query && matches.length &&
        (!mobile.matches || sheet.open)) {
      e.preventDefault();
      fieldSearch(false);
      return;
    }
    if (e.target === fieldQuery) {
      if (e.key === "ArrowUp" || e.key === "ArrowDown") {
        e.preventDefault();
        move(selected + (e.key === "ArrowUp" ? -1 : 1));
      } else if (e.key === "Enter") {
        e.preventDefault();
        if (sheet.open) closeSheet();
        else move(selected, true);
      }
      return;
    }
    if (!sheet.open && (e.key === "F3" || (e.target === query && e.key === "Enter")) && appliedQuery.trim()) {
      e.preventDefault();
      findStep(e.shiftKey ? -1 : 1);
      return;
    }
    if (!sheet.open && e.key === "Escape" && (appliedQuery || (e.target === query && matches.length))) {
      e.preventDefault();
      query.value = "";
      refresh(true);
      if (!matches.length) query.focus();
      return;
    }
    if (e.key === "Escape" && !sheet.open && scope !== report.scope) {
      e.preventDefault();
      button("reset").click();
      return;
    }
    if (e.target === query) {
      if (e.key === "Enter" || e.key === "ArrowDown") {
        e.preventDefault();
        move(selected, true);
      }
      return;
    }
    if (e.key === "/" && !sheet.open) {
      e.preventDefault();
      query.focus();
      query.select();
      return;
    }
    if (e.key === "?" && !sheet.open) {
      e.preventDefault();
      guide.showModal();
      return;
    }
    const target = new Map([
      ["ArrowDown", selected + 1], ["ArrowUp", selected - 1],
      ["Home", 0], ["End", matches.length - 1],
      ["PageUp", page(-1)], ["PageDown", Math.min(page(1), matches.length - 1)],
    ]).get(e.key);
    if (target !== undefined && matches.length) {
      e.preventDefault();
      move(target, true);
    }
  });

  function layout() {
    if (mobile.matches) sheet.append(inspector);
    else {
      if (sheet.open) closeSheet();
      get("main").append(inspector);
    }
  }
  mobile.addEventListener("change", layout);
  layout();
  get("main").hidden = false;
  refresh();
}

document.addEventListener("pointerdown", () => document.body.classList.add("pointer"), true);
document.addEventListener("keydown", () => document.body.classList.remove("pointer"), true);

// Set the palette before parsing the potentially large embedded data block.
applyAppearance();
prefersDark.addEventListener("change", applyAppearance);
document.addEventListener("DOMContentLoaded", () => {
  document.querySelectorAll<HTMLElement>("[data-icon]").forEach(node => {
    node.replaceWith(icon(node.dataset.icon as keyof typeof paths));
  });
  appearanceControl();
  try {
    const data = get("#rowlens-data");
    const report = parseReport(data.textContent ?? "");
    data.remove();
    start(report);
  } catch {
    get("main").hidden = true;
    button("help").hidden = true;
    get("#error").hidden = false;
    text("#error", "此文件不包含可读取的对账数据。请在行鉴中重新导出 HTML 报告。");
  }
});
