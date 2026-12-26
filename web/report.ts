import {
  type Difference, type Kind, type Report, type Scope, type SourceRow,
  FIELD_PAGE_SIZE, PAGE_SIZE, cell, clip, columnLabel, createFilter,
  fieldPage, keyPositions, keyText, kinds, labels, pageRange, parseReport,
} from "./model.ts";

const paths = {
  search: "M17 17l5 5M19 11a8 8 0 1 1-16 0 8 8 0 0 1 16 0Z",
  all: "M6 3h12q3 0 3 3v12q0 3-3 3H6q-3 0-3-3V6q0-3 3-3ZM3 9h18M3 15h18",
  lock: "M7 10h10q2 0 2 2v7q0 2-2 2H7q-2 0-2-2v-7q0-2 2-2ZM8 10V7a4 4 0 0 1 8 0v3M12 15v2",
  help: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM9.5 9a2.6 2.6 0 1 1 4 2.4c-1 .7-1.5.9-1.5 2.3M12 17h.01",
  close: "m6 6 12 12M18 6 6 18",
  left: "m14 5-7 7 7 7",
  right: "m10 5 7 7-7 7",
  up: "m5 15 7-7 7 7",
  down: "m5 9 7 7 7-7",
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

function summaryText(row: Difference, report: Report, nonKey: number): HTMLElement {
  const summary = el("span", "preview");
  if (row.kind === "Conflict") {
    // Duplicate keys are indistinguishable in the list without their source.
    const source = row.left ? `原表 #${row.left.record}` : `新表 #${row.right?.record}`;
    summary.textContent = `${source} · ${clip(row.issue || "需要核对来源记录")}`;
  } else if (row.kind === "Changed") {
    summary.classList.add("comparison");
    const first = row.changed[0]!;
    summary.append(
      el("span", "name", clip(columnLabel(report, first), 36)),
      el("span", "old", clip(cell(row.left, first))),
      icon("arrow"),
      el("span", "new", clip(cell(row.right, first))),
    );
    if (row.changed.length > 1) summary.append(el("small", "", "另 " + (row.changed.length - 1) + " 列"));
  } else {
    const record = row.left ?? row.right;
    summary.textContent = nonKey >= 0 ? clip(cell(record, nonKey)) :
      (row.left ? "仅原表" : "仅新表") + " #" + record?.record;
  }
  return summary;
}

function renderValue(row: SourceRow | null, index: number) {
  const td = el("td");
  const raw = row?.values[index];
  if (!raw) {
    td.append(el("span", "absent", cell(row, index)));
    return td;
  }
  const value = el("bdi", "value", clip(raw, 256));
  td.append(value);
  if (raw.length > 256) {
    const expand = el("button", "expand", "展开全文");
    expand.setAttribute("aria-expanded", "false");
    expand.onclick = () => {
      const open = expand.getAttribute("aria-expanded") === "false";
      // Defer the cost of laying out an unusually large value until requested.
      if (open) {
        const area = el("textarea", "raw");
        area.readOnly = true;
        area.setAttribute("aria-label", "字段原文");
        area.value = raw;
        value.replaceWith(area);
      } else {
        td.querySelector("textarea")?.replaceWith(value);
      }
      expand.setAttribute("aria-expanded", String(open));
      expand.textContent = open ? "收起" : "展开全文";
    };
    td.append(expand);
  } else if (!raw.trim()) {
    td.append(el("small", "whitespace", `空白字符 × ${raw.length}`));
  }
  return td;
}

function start(report: Report) {
  const filter = createFilter(report);
  const keys = keyPositions(report);
  const keySet = new Set(keys);
  const nonKey = report.headers.findIndex((_, i) => !keySet.has(i));
  const query = get<HTMLInputElement>("#query");
  const records = get("#records");
  const fields = get("#fields");
  const pages = get<HTMLSelectElement>("#pages");
  const changesOnly = get<HTMLInputElement>("#changes-only");
  const inspector = get("#inspector");
  const sheet = get<HTMLDialogElement>("#sheet");
  const guide = get<HTMLDialogElement>("#guide");
  const nav = get("#filters");
  const categories = new Map<Scope, HTMLButtonElement>();
  let scope = report.scope;
  let matches: Difference[] = [];
  let selected = 0;
  let anchor: Difference | undefined;
  let appliedQuery = "";
  let composing = false;
  let columnStart = 0;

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

  function renderFields() {
    const row = matches[selected]!;
    const range = fieldPage(report, row, changesOnly.checked, columnStart);
    const changed = new Set<number>();
    if (changesOnly.checked && row.kind === "Changed") {
      for (const i of range.indexes) changed.add(i);
    } else {
      for (const i of row.changed) if (i >= range.start && i < range.end) changed.add(i);
    }
    const fragment = document.createDocumentFragment();
    for (const i of range.indexes) {
      const tr = el("tr", changed.has(i) ? "modified" : "");
      const label = columnLabel(report, i);
      const name = el("th");
      name.scope = "row";
      if (keySet.has(i)) {
        const key = el("span", "key-symbol");
        key.title = "主键";
        key.append(icon("key"), el("span", "sr-only", "主键 "));
        name.append(key);
      }
      if (changed.has(i)) name.append(el("span", "sr-only", "已修改 "));
      name.append(el("bdi", "", clip(label, 256)));
      if (label.length > 256) name.title = label;
      tr.append(name, renderValue(row.left, i), renderValue(row.right, i));
      fragment.append(tr);
    }
    fields.replaceChildren(fragment);
    get(".columns").scrollTop = 0;
    get("#field-pages").hidden = range.pages <= 1;
    text("#field-range", `字段 ${num(range.start + 1)}–${num(range.end)} / ${num(range.count)}`);
    button("field-prev").disabled = range.start === 0;
    button("field-next").disabled = range.end === range.count;
    describeFields(row);
  }

  function describeFields(row: Difference) {
    const filtered = row.kind === "Changed" && changesOnly.checked;
    const partial = filtered || !get("#field-pages").hidden;
    const explanation = {
      Added: "仅在新表中出现", Removed: "仅在原表中出现",
      Changed: `${num(row.changed.length)} 个字段有变化`, Conflict: "此记录未自动配对",
    };
    text("#field-count", partial && appliedQuery.trim() ? "搜索范围包含未显示的列" : explanation[row.kind]);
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
    if (!row) return;
    // Keep the field page, scroll position and expanded values when filtering
    // to the same record, even across an empty intermediate search.
    if (row === anchor) {
      describeFields(row);
      return;
    }
    anchor = row;

    get("#kind").replaceChildren(badge(row.kind));
    text("#key-value", keyText(row, keys));
    get("#issue").hidden = !row.issue;
    text("#issue", clip(row.issue, 1024));
    text("#from", row.left ? `#${num(row.left.record)}` : "—");
    text("#to", row.right ? `#${num(row.right.record)}` : "—");
    get("#changes-filter").hidden = row.kind !== "Changed";
    columnStart = 0;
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
      line.append(badge(row.kind), el("bdi", "id", keyText(row, keys)), summaryText(row, report, nonKey));
      line.onclick = () => {
        selected = i;
        updateSelection(false);
        if (mobile.matches) sheet.showModal();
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
  changesOnly.onchange = () => { columnStart = 0; renderFields(); };
  button("field-prev").onclick = () => { columnStart -= FIELD_PAGE_SIZE; renderFields(); };
  button("field-next").onclick = () => { columnStart += FIELD_PAGE_SIZE; renderFields(); };
  button("back").onclick = () => sheet.close();
  sheet.onclose = () => {
    records.querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus({ preventScroll: true });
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
  query.addEventListener("compositionstart", () => { composing = true; });
  query.addEventListener("compositionend", () => {
    composing = false;
    if (query.value !== appliedQuery) refresh();
  });
  query.addEventListener("input", e => {
    if (!composing && !(e instanceof InputEvent && e.isComposing) && query.value !== appliedQuery) refresh();
  });

  document.addEventListener("keydown", e => {
    if (composing || e.isComposing || e.keyCode === 229 || e.altKey || guide.open) return;
    if (e.target instanceof HTMLSelectElement || e.target instanceof HTMLTextAreaElement) return;
    if (e.metaKey || e.ctrlKey) {
      if (!sheet.open && !e.shiftKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        query.focus();
        query.select();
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
      if (sheet.open) sheet.close();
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

document.querySelectorAll<HTMLElement>("[data-icon]").forEach(node => {
  node.replaceWith(icon(node.dataset.icon as keyof typeof paths));
});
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
