// Optional real-browser smoke test. Set CHROME to a local Chromium executable.
import { chromium } from "playwright-core";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { join } from "node:path";
import { tmpdir } from "node:os";
import assert from "node:assert/strict";
import { irregular, sample, scoped } from "./fixture.mjs";

const template = await readFile(new URL("../../assets/report/index.html", import.meta.url), "utf8");
const folder = await mkdtemp(join(tmpdir(), "rowlens-web-"));
const browser = await chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: "chrome" });

try {
  const page = await browser.newPage({ offline: true, reducedMotion: "reduce" });
  const errors = [];
  page.on("pageerror", err => errors.push(err.message));
  page.on("console", msg => { if (msg.type() === "error") errors.push(msg.text()); });
  page.on("request", req => { if (!req.url().startsWith("file:")) errors.push(req.url()); });
  page.setDefaultTimeout(4000);

  async function open(data, name) {
    const path = join(folder, name + ".html");
    const payload = JSON.stringify(data).replaceAll("<", "\\u003c");
    await writeFile(path, template.replace("__ROWLENS_DATA__", () => payload));
    await page.goto(pathToFileURL(path).href);
    assert.deepEqual(errors, []);
    await page.locator("main").waitFor();
  }

  async function snapshot(name) {
    if (process.env.ROWLENS_SHOTS) {
      await page.evaluate(() => Promise.allSettled(document.getAnimations().map(a => a.finished)));
      await page.screenshot({ path: join(process.env.ROWLENS_SHOTS, name + ".png") });
    }
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }

  const locate = selector => page.locator(selector);
  const click = selector => locate(selector).click();
  const press = key => page.keyboard.press(key);
  const focused = selector => page.evaluate(s => document.activeElement.matches(s), selector);
  const query = locate("#query");
  async function lineIcons() {
    assert.equal(await locate("[data-icon]").count(), 0);
    assert.ok(await locate("svg.icon").count() > 10);
    assert.ok(await locate("svg.icon").evaluateAll(icons => icons.every(svg =>
      svg.getAttribute("viewBox") === "0 0 24 24" && svg.getAttribute("aria-hidden") === "true" &&
      svg.querySelector("path")?.getTotalLength() > 0)));
    assert.ok(await locate("svg path, svg rect").evaluateAll(paths => paths.every(path => {
      const style = getComputedStyle(path);
      return style.fill === "none" && style.stroke !== "none" && parseFloat(style.strokeWidth) > 0 &&
        style.strokeLinecap === "round" && style.strokeLinejoin === "round";
    })));
    assert.ok(await locate("select").evaluateAll(selects => selects.every(select =>
      getComputedStyle(select).appearance === "none" && select.nextElementSibling?.matches("svg.icon"))));
  }
  async function closeAndFocus(selector) {
    // Dialog close events run in a later task. Move focus before that event
    // to reproduce a quick tap on the next control without a timing gamble.
    await page.evaluate(async target => {
      const sheet = document.querySelector("#sheet");
      const closed = new Promise(resolve => sheet.addEventListener("close", resolve, { once: true }));
      document.querySelector("#back").click();
      const next = document.querySelector(target);
      next.focus();
      next.click();
      await closed;
    }, selector);
  }

  await open(sample(173), "demo");
  await lineIcons();
  assert.equal(await locate("dialog[open]").count(), 0);
  assert.ok(await locate("#scope-open").isHidden());
  for (const width of [1440, 1024, 825, 390, 320]) {
    await page.setViewportSize({ width, height: 850 });
    await snapshot("demo-" + width);
    assert.ok((await locate(".top strong").boundingBox()).height < 30);
    assert.ok((await locate("h1").boundingBox()).height < 30);
    await locate(".data-row").first().click();
    if (width <= 840) {
      assert.ok(await locate("#sheet").isVisible());
      await snapshot("sheet-" + width);
      await press("Escape");
      await locate("#sheet").waitFor({ state: "hidden" });
    } else {
      assert.equal(await locate("#fields tr").count(), 7);
      await locate("#changes-only").focus();
      await press("Space");
      assert.ok(await locate("#changes-only").isChecked());
      assert.ok(await locate("#changes-filter .icon:last-child").isVisible());
      assert.equal(await locate("#fields tr").count(), 3);
      await click("#changes-only");
      assert.ok(await locate("#changes-filter .icon:last-child").isHidden());
    }
  }

  await click("#help");
  await locate("#guide dl").evaluate(node => node.scrollIntoView({ block: "end" }));
  assert.ok(await locate("#guide").evaluate(d => d.scrollWidth <= d.clientWidth &&
    d.querySelector("button").getBoundingClientRect().top >= d.getBoundingClientRect().top));
  await snapshot("guide-320");
  await click("#guide button");
  assert.ok(await focused("#help"));

  await page.setViewportSize({ width: 1240, height: 700 });
  await click("#help");
  await press("Escape");
  await click(".category.Conflict");
  assert.equal(await locate(".data-row").count(), 43);
  assert.match(await locate(".preview").first().textContent(), /^原表 #5 · /);
  assert.ok(await locate("#fields").getByText("附加值").isVisible());
  assert.equal(await locate("#changes-filter").isVisible(), false);
  await press("/");
  await page.keyboard.type("SO-240111");
  assert.equal(await locate(".data-row").count(), 1);
  await press("Escape");
  assert.ok(await focused('.data-row[aria-pressed="true"]'));
  await click(".category.all");
  assert.equal(await locate("#position").textContent(), "4 / 173");
  await press("ArrowDown");
  assert.equal(await locate("#key-value").textContent(), "SO-240112 / 01");
  await press("PageDown");
  assert.equal(await locate("#pages").inputValue(), "2");
  await press("End");
  assert.equal(await locate("#position").textContent(), "173 / 173");
  assert.equal(await locate("#next").isDisabled(), true);
  await press("Home");
  assert.equal(await locate("#position").textContent(), "1 / 173");
  await click("#next-page");
  await click("#prev-page");
  await locate("#pages").selectOption("3");
  assert.equal(await locate("#position").textContent(), "101 / 173");
  await locate("#query").fill("unavailable");
  assert.ok(await locate("#empty").isVisible());
  assert.equal(await locate("#hit").textContent(), "0 / 0");
  assert.ok(await locate("#find-next").isDisabled());
  await press("Enter");
  assert.ok(await focused("#query"));
  await click("#reset");
  assert.equal(await locate(".data-row").count(), 50);
  assert.equal(await locate("#position").textContent(), "101 / 173");

  await query.fill("杭州");
  await press("Shift+Enter");
  assert.equal(await locate("#pages").inputValue(), "2");
  assert.equal(await locate("#hit").textContent(), "100 / 173");
  await press("Enter");
  assert.ok(await focused("#query"));
  assert.equal(await locate("#pages").inputValue(), "3");
  await click("#find-next");
  await press("Shift+F3");
  assert.equal(await locate("#hit").textContent(), "101 / 173");
  await click("#clear");
  assert.ok(await focused("#query"));
  await press("Escape");
  await press("End");
  await press("Control+f");
  assert.ok(await focused("#query"));
  await query.fill("杭州");
  await press("F3");
  assert.equal(await locate("#hit").textContent(), "1 / 173");
  await press("Shift+Enter");
  assert.equal(await locate("#hit").textContent(), "173 / 173");

  await query.evaluate(node => {
    node.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    node.value = "待选词";
    node.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true }));
    for (const key of ["Enter", "Escape", "F3"]) {
      node.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, isComposing: true, key }));
    }
  });
  assert.equal(await query.inputValue(), "待选词");
  assert.equal(await locate("#hit").textContent(), "173 / 173");
  await query.evaluate(node => node.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })));
  assert.ok(await locate("#empty").isVisible());
  await press("Escape");
  assert.equal(await locate("#position").textContent(), "173 / 173");

  const duplicates = sample(120);
  for (const [i, record] of [[3, 8], [7, 9], [103, 10]]) {
    Object.assign(duplicates.rows[i], {
      left: null, right: { record, values: ["SO-240112", "02", "书签", "杭州", "1", "3.00", "已付"] },
      issue: "匹配键重复",
    });
  }
  await open(duplicates, "duplicates");
  await query.fill("SO-240112 匹配键重复");
  await press("Shift+Enter");
  assert.equal(await locate("#to").textContent(), "#10");
  await click(".category.Conflict");
  await click(".category.all");
  assert.equal(await locate("#hit").textContent(), "3 / 3");
  await press("Escape");
  assert.equal(await locate("#position").textContent(), "104 / 120");
  assert.equal(await locate("#to").textContent(), "#10");
  await click(".category.Conflict");
  await click(".category.all");
  assert.equal(await locate("#to").textContent(), "#10");
  assert.equal(await locate("#pages").inputValue(), "3");

  const full = sample(5000);
  full.total = 52000;
  full.truncated = true;
  await open(full, "limited");
  assert.ok(await locate("#notice").isVisible());
  assert.equal(await locate(".data-row").count(), 50);
  await locate("#query").fill("SO-245107");
  assert.equal(await locate(".data-row").count(), 1);
  await page.setViewportSize({ width: 320, height: 650 });
  await query.fill("杭州");
  assert.equal(await locate("#hit").textContent(), "5,000 / 5,000");
  assert.ok((await query.boundingBox()).width >= 90);
  const selectBox = await locate("#pages").boundingBox();
  assert.ok(selectBox.x + selectBox.width <= (await locate("#next-page").boundingBox()).x);
  await snapshot("find-320");
  await click(".data-row[aria-pressed=true]");
  assert.ok((await locate(".inspector-title h2").boundingBox()).height < 30);
  await closeAndFocus("#query");
  assert.ok(await focused("#query"), "closing details must not steal the next search focus");
  await click(".data-row[aria-pressed=true]");
  await closeAndFocus("#help");
  assert.ok(await focused("#guide button"));
  await press("Escape");
  await locate("#guide").waitFor({ state: "hidden" });
  assert.ok(await focused("#help"));
  await click(".data-row[aria-pressed=true]");
  await press("Escape");
  await locate("#sheet").waitFor({ state: "hidden" });
  await query.focus();
  await press("Enter");
  assert.equal(await locate("#hit").textContent(), "1 / 5,000");
  assert.ok(await focused("#query"));
  assert.equal(await locate("#sheet").isVisible(), false);
  await click(".data-row[aria-pressed=true]");
  await click("#next");
  await press("Escape");
  await locate("#sheet").waitFor({ state: "hidden" });
  await page.waitForSelector(".data-row[aria-pressed=true]:focus");
  assert.equal(await locate("#hit").textContent(), "2 / 5,000");
  await click(".data-row[aria-pressed=true]");
  await page.setViewportSize({ width: 1240, height: 700 });
  await page.waitForSelector("main > #inspector");
  assert.ok(await focused(".data-row[aria-pressed=true]"));
  await press("Control+f");
  assert.ok(await focused("#query"));

  const unsafe = '</script><img src="https://example.invalid/">\u0000\n$&\n<script>window.X = true</script>';
  const wide = sample(1);
  wide.headers.push(...Array.from({ length: 400 }, (_, i) => String(i)));
  wide.rows[0].left.values[0] = unsafe + "\n".repeat(50);
  wide.rows[0].right.values[2] = "中".repeat(40_000) + "末尾";
  wide.scope = "Changed";
  await open(wide, "wide");
  assert.equal(await locate(".category").count(), 1);
  assert.ok((await locate(".data-row").first().boundingBox()).height <= 60);
  assert.ok((await locate(".identity").boundingBox()).height <= 60);
  assert.equal(await locate("img").count(), 0);
  assert.equal(await page.evaluate(() => typeof window.X), "undefined");
  assert.ok((await locate("#fields").textContent()).includes(unsafe));
  await click(".expand");
  assert.equal((await locate(".raw").inputValue()).length, 40_002);
  await query.fill("末尾");
  assert.equal(await locate("#hit").textContent(), "1 / 1");
  assert.ok(await locate(".raw").isVisible());
  await press("Escape");
  await click(".expand");
  await click("#changes-only");
  await query.fill("末尾");
  assert.match(await locate("#field-count").textContent(), /全文搜索含隐藏列/);
  await press("Escape");
  await click("#changes-only");
  assert.equal(await locate("#fields tr").count(), 64);
  await click("#field-next");
  assert.equal(await locate("#field-range").textContent(), "字段 65–128 / 407");
  await query.fill("unavailable");
  await press("Escape");
  assert.equal(await locate("#field-range").textContent(), "字段 65–128 / 407");
  await click("#field-prev");
  assert.equal(await locate("#field-range").textContent(), "字段 1–64 / 407");

  const ledger = sample(16);
  for (let i = 8; i <= 500; i++) ledger.headers.push("结算金额 " + i);
  ledger.headers[450] = "核算依据" + "甲".repeat(320) + "长列名后缀";
  for (const [i, row] of ledger.rows.entries()) {
    for (const source of [row.left, row.right]) {
      if (!source) continue;
      while (source.values.length < 500) source.values.push("0.00");
      source.values[449] = (123456 + i) + ".78";
    }
  }
  ledger.rows[0].right.values[449] = "123459.68";
  ledger.rows[0].changed.push(449);
  const fieldQuery = locate("#field-query");
  const firstVisibleField = () => page.evaluate(() => {
    const top = document.querySelector(".columns thead th").getBoundingClientRect().bottom;
    return [...document.querySelectorAll("#fields tr")].find(tr => tr.getBoundingClientRect().bottom > top + 1)?.dataset.column;
  });
  await open(ledger, "ledger");
  await query.fill("杭州");
  assert.equal(await locate("#record-nav").isVisible(), false);
  await press("Control+Shift+f");
  assert.ok(await focused("#field-query"));
  await fieldQuery.fill("结算金额 450");
  assert.equal(await locate("#fields tr").count(), 1);
  assert.ok(await locate('#fields tr.modified[data-column="449"]').isVisible());
  assert.match(await locate("#fields").textContent(), /123459\.68/);
  await snapshot("field-filter");
  await press("ArrowDown");
  assert.ok(await focused("#field-query"));
  assert.match(await locate("#fields").textContent(), /123457\.78/);
  assert.equal(await firstVisibleField(), "449");
  await press("ArrowUp");
  await press("Enter");
  assert.ok(await focused('.data-row[aria-pressed="true"]'));
  assert.equal(await fieldQuery.inputValue(), "结算金额 450");
  await press("Control+Shift+f");
  assert.ok(await fieldQuery.evaluate(node => node.selectionEnd - node.selectionStart === node.value.length));
  await press("Escape");
  assert.equal(await query.inputValue(), "杭州");
  assert.ok(await focused("#field-open"));
  assert.equal(await locate("#field-range").textContent(), "字段 449–500 / 500");
  assert.equal(await firstVisibleField(), "449");
  await press("ArrowDown");
  assert.equal(await firstVisibleField(), "449");
  await press("ArrowUp");
  await click(".category.Changed");
  await click("#field-open");
  await fieldQuery.fill("450");
  await fieldQuery.evaluate(node => {
    node.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    node.value = "输入法";
    node.dispatchEvent(new InputEvent("input", { bubbles: true, isComposing: true }));
    for (const key of ["Enter", "Escape", "ArrowDown"]) {
      node.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, isComposing: true, key }));
    }
  });
  assert.equal(await firstVisibleField(), "449");
  assert.equal(await locate("#hit").textContent(), "1 / 4");
  await fieldQuery.evaluate(node => {
    node.value = "450";
    node.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
  });
  await click("#changes-only");
  assert.equal(await firstVisibleField(), "449");
  await press("Control+Shift+f");
  await press("ArrowDown");
  assert.match(await locate(".no-fields").textContent(), /匹配的字段没有变化/);
  await snapshot("field-unchanged");
  await click(".no-fields button");
  assert.ok(await focused("#field-query"));
  assert.equal(await firstVisibleField(), "449");
  assert.equal(await locate("#changes-only").isChecked(), false);
  await fieldQuery.fill("没有这个字段");
  assert.match(await locate(".no-fields").textContent(), /没有匹配的字段名/);
  await click(".no-fields button");
  assert.equal(await fieldQuery.inputValue(), "");
  assert.equal(await firstVisibleField(), "449");
  await fieldQuery.fill("长列名后缀");
  await click("th .expand");
  assert.equal(await locate("th .raw").inputValue(), ledger.headers[450]);
  await click("#field-clear");
  assert.equal(await firstVisibleField(), "450");

  await page.setViewportSize({ width: 320, height: 640 });
  await press("Control+Shift+f");
  assert.ok(await locate("#sheet").isVisible());
  assert.ok(await locate("#record-nav").isVisible());
  await fieldQuery.fill("结算金额 450");
  assert.ok((await fieldQuery.boundingBox()).width > 90);
  await snapshot("field-320");
  await page.setViewportSize({ width: 320, height: 430 });
  assert.ok((await locate(".columns").boundingBox()).height > 210);
  assert.ok(await locate("#fields tr").evaluate(tr => tr.getBoundingClientRect().right <= innerWidth));
  await click("#previous");
  assert.equal(await firstVisibleField(), "449");
  await fieldQuery.focus();
  await press("Enter");
  await locate("#sheet").waitFor({ state: "hidden" });
  assert.ok(await focused(".data-row[aria-pressed=true]"));
  await press("Control+Shift+f");
  assert.equal(await fieldQuery.inputValue(), "结算金额 450");
  await press("Escape");
  assert.ok(await locate("#sheet").isVisible());
  assert.equal(await firstVisibleField(), "449");
  await press("Escape");
  await locate("#sheet").waitFor({ state: "hidden" });
  assert.equal(await query.inputValue(), "杭州");
  await open(sample(0), "same");
  assert.ok(await locate("#empty").isVisible());
  assert.equal(await locate("#reset").isVisible(), false);

  const details = sample(1);
  const change = details.rows[0];
  const nearLimit = "x".repeat(4 * 1024 * 1024 - 1024);
  const delivery = "【配送】送达前请先与收货方电话确认，签收后登记包装完好情况。".repeat(80) + "华东仓库已签收";
  details.headers.splice(4, 3, "配送备注", "状态备注", "备注原文");
  change.left.values.splice(4, 3, delivery + " ", "订单📦\r\n补充说明", nearLimit + "A");
  change.right.values.splice(4, 3, delivery, "订单📦\n补充说明", nearLimit + "B");
  await page.setViewportSize({ width: 1240, height: 800 });
  await open(details, "differences");
  const markers = () => locate("#difference mark").allTextContents();
  const codes = () => locate("#difference code").allTextContents();
  const differenceFits = () => locate("#difference").evaluate(d => d.scrollWidth <= d.clientWidth);
  await press("Control+Shift+f");
  await fieldQuery.fill("备注");
  await press("Control+Enter");
  assert.equal(await locate("#difference").isVisible(), false);
  await fieldQuery.fill("配送");
  await press("Control+Enter");
  assert.ok(await focused("#difference header button"));
  assert.equal(await locate("#difference-position").textContent(), "第 2,408 位");
  assert.deepEqual(await markers(), ["空格", "字段结束"]);
  assert.deepEqual(await codes(), ["U+0020", ""]);
  assert.equal(await locate("#difference .source small").first().textContent(), "仅预览前 160 位");
  assert.equal(await locate("textarea").count(), 0);
  await snapshot("difference-light");
  await locate("#difference .expand").first().click();
  assert.equal(await locate("#difference textarea").inputValue(), delivery + " ");
  assert.equal(await locate("#difference .source small").first().isVisible(), false);
  await press("Escape");
  assert.ok(await focused("#field-query"));
  assert.equal(await locate("textarea").count(), 0);
  await fieldQuery.fill("原文");
  await click(".compare");
  assert.equal(await locate("#difference-position").textContent(), "第 4,193,281 位");
  assert.deepEqual(await markers(), ["A", "B"]);
  assert.ok((await locate("#difference").textContent()).length < 600);
  await click("#difference header button");
  assert.ok(await focused(".compare"));
  await press("Control+Shift+f");
  await fieldQuery.fill("状态");
  await press("Meta+Enter");
  assert.deepEqual(await markers(), ["回车 CR", "换行 LF"]);
  assert.deepEqual(await codes(), ["U+000D", "U+000A"]);
  assert.equal(await locate("#difference-position").textContent(), "第 4 位");
  await page.setViewportSize({ width: 320, height: 640 });
  await page.waitForSelector("#sheet #inspector", { state: "attached" });
  await page.emulateMedia({ colorScheme: "dark" });
  assert.ok(await differenceFits());
  await snapshot("difference-dark-320");
  await press("Escape");
  assert.ok(await focused("#field-query"));
  assert.ok(await locate("#sheet").isVisible());
  await fieldQuery.fill("配送");
  await press("Control+Enter");
  await page.setViewportSize({ width: 320, height: 430 });
  await page.emulateMedia({ forcedColors: "active" });
  assert.ok(await differenceFits());
  assert.ok(await locate("#difference mark").first().evaluate(n => {
    const s = getComputedStyle(n);
    return s.borderWidth === "2px" && s.color !== s.backgroundColor;
  }));
  await snapshot("difference-forced");
  await page.emulateMedia({ colorScheme: "light" });
  await snapshot("difference-forced-light");
  await press("Escape");
  assert.ok(await focused("#field-query"));
  assert.equal(await fieldQuery.inputValue(), "配送");
  await press("Escape");
  assert.ok(await focused("#field-open"));
  await press("Escape");
  assert.ok(await focused(".data-row[aria-pressed=true]"));
  await page.emulateMedia({ forcedColors: "none" });

  const mode = locate("#appearance");
  const theme = value => page.waitForSelector(`html[data-theme="${value}"]:not(.changing-theme)`);
  await page.addInitScript(() => {
    document.addEventListener("readystatechange", () => {
      if (document.readyState === "interactive") window.themeAtParse = document.documentElement.dataset.theme;
    });
  });
  await page.setViewportSize({ width: 1240, height: 800 });
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "no-preference" });
  await open(sample(173), "appearance");
  assert.equal(await mode.inputValue(), "system");
  assert.equal(await page.evaluate(() => window.themeAtParse), "dark");
  await theme("dark");
  await lineIcons();
  await locate(".data-row").nth(3).hover();
  await snapshot("dark-hover");
  await query.fill("杭州");
  await press("Shift+Enter");
  await press("Control+Shift+f");
  await fieldQuery.fill("城市");
  const scroll = await locate("#records").evaluate(node => node.scrollTop);
  await page.emulateMedia({ colorScheme: "light" });
  await theme("light");
  assert.ok(await focused("#field-query"));
  assert.equal(await locate("#records").evaluate(node => node.scrollTop), scroll);
  assert.equal(await locate("#hit").textContent(), "173 / 173");
  assert.equal(await locate("#fields tr").count(), 1);
  await mode.selectOption("dark");
  await theme("dark");
  const stored = await page.evaluate(() => {
    try { return Array.from({ length: localStorage.length }, (_, i) => [localStorage.key(i), localStorage.getItem(localStorage.key(i))]); }
    catch { return null; }
  });
  if (stored) assert.deepEqual(stored, [["rowlens-appearance", "dark"]]);
  assert.equal(await fieldQuery.inputValue(), "城市");
  assert.equal(await locate("#pages").inputValue(), "4");
  await mode.selectOption("system");
  await theme("light");
  await click("#help");
  await page.emulateMedia({ colorScheme: "dark" });
  await theme("dark");
  assert.ok(await focused("#guide button"));
  assert.ok(await locate("#guide").evaluate(d => getComputedStyle(d).backgroundColor === getComputedStyle(document.documentElement).backgroundColor));
  await snapshot("dark-guide");
  await press("Escape");
  await page.setViewportSize({ width: 320, height: 640 });
  await click(".data-row[aria-pressed=true]");
  await snapshot("dark-sheet");
  await page.emulateMedia({ colorScheme: "light", reducedMotion: "reduce" });
  await theme("light");
  assert.ok(await locate("#sheet").isVisible());
  assert.equal(await firstVisibleField(), "3");
  await click("#back");
  await mode.focus();
  await press("End");
  await theme("dark");
  assert.ok(await focused("#appearance"));
  await snapshot("dark-320");
  await page.emulateMedia({ forcedColors: "active" });
  assert.equal(await locate(".data-row[aria-pressed=true]").evaluate(n => getComputedStyle(n, "::before").borderLeftWidth), "3px");
  await click(".data-row[aria-pressed=true]");
  assert.equal(await locate("#changes-only").evaluate(n => getComputedStyle(n).opacity), "1");
  await click("#back");

  // file:// and browser privacy settings can both deny Web Storage access.
  await page.addInitScript(() => {
    Object.defineProperty(window, "localStorage", { get() { throw new DOMException("Storage denied", "SecurityError"); } });
  });
  await page.emulateMedia({ colorScheme: "light", forcedColors: "none" });
  await open(sample(), "private");
  await theme("light");
  await mode.selectOption("dark");
  await theme("dark");
  await query.fill("SO-240108");
  assert.equal(await locate("#hit").textContent(), "1 / 1");
  await page.setViewportSize({ width: 1280, height: 800 });
  await open(scoped(), "paired-columns");
  const scopeQuery = locate("#scope-query");
  const scopeView = locate("#scope-view");
  const scopeRows = locate("#scope-list tr");
  const scopeTable = locate(".scope-table");
  const scopeHint = locate("#scope-hint");
  await press("Control+Shift+f");
  await fieldQuery.fill("结算");
  assert.equal(await locate("#fields tr").count(), 1);
  assert.equal(await locate("#fields .alias .value").textContent(), "结算单价");
  await press("Control+Enter");
  assert.ok(await locate("#difference").isVisible());
  assert.equal(await locate("#difference-name .alias .value").textContent(), "结算单价");
  await press("Escape");
  assert.ok(await focused("#field-query"));
  await snapshot("scope-field");
  await press("Control+Shift+m");
  assert.ok(await focused("#scope-query"));
  assert.equal(await scopeRows.count(), 48);
  await snapshot("scope-pairs");
  assert.equal(await locate("#scope-range").textContent(), "共 48 项");
  assert.ok(await locate("#scope-next").isHidden());
  // ResizeObserver measures overflow after the dialog enters layout.
  // A synchronous visibility probe can still see the closed dialog's state.
  await scopeHint.waitFor({ state: "visible" });
  assert.ok(await scopeTable.evaluate(t => t.scrollHeight > t.clientHeight && t.scrollTop === 0));
  assert.equal(await scopeHint.textContent(), "向下滚动");
  assert.ok(await locate("#scope-hint svg").isVisible());
  await scopeTable.evaluate(t => { t.scrollTop = t.scrollHeight / 2 - t.clientHeight / 2; });
  await page.waitForFunction(() => document.querySelector("#scope-hint").textContent === "上下滚动");
  await press("Enter");
  assert.ok(await focused(".scope-table"));
  await press("End");
  await page.waitForFunction(() => document.querySelector("#scope-hint").textContent.includes("向上"));
  assert.ok(await scopeTable.evaluate(t => Math.abs(t.scrollHeight - t.clientHeight - t.scrollTop) <= 1));
  assert.match(await scopeRows.last().textContent(), /商品属性48/);
  await scopeView.selectOption("keys");
  assert.equal(await scopeRows.count(), 2);
  await scopeHint.waitFor({ state: "hidden" });
  assert.ok(await scopeTable.evaluate(t => t.scrollHeight <= t.clientHeight));
  assert.match(await scopeRows.first().textContent(), /键 1明细编号/);
  await scopeView.selectOption("renamed");
  assert.equal(await scopeRows.count(), 2);
  await scopeQuery.dispatchEvent("compositionstart");
  await scopeQuery.fill("订单");
  assert.equal(await scopeRows.count(), 2);
  await scopeQuery.dispatchEvent("compositionend");
  assert.equal(await scopeRows.count(), 1);
  assert.match(await scopeRows.first().textContent(), /订单号订单编号/);
  await scopeQuery.fill("无结果");
  assert.equal(await locate("#scope-range").textContent(), "共 0 项");
  await press("Escape");
  assert.ok(await focused("#scope-query"));
  assert.equal(await scopeRows.count(), 2);
  await press("Escape");
  assert.ok(await focused("#field-query"));
  assert.equal(await fieldQuery.inputValue(), "结算");
  await page.setViewportSize({ width: 320, height: 480 });
  await click(".data-row");
  await fieldQuery.focus();
  await press("Control+Shift+m");
  await scopeView.selectOption("ignored");
  assert.equal(await scopeRows.count(), 4);
  await mode.evaluate(n => { n.value = "dark"; n.dispatchEvent(new Event("change")); });
  await snapshot("scope-ignored-320");
  for (const selector of ["#column-scope", ".scope-tools", ".scope-table", ".top", "#fields"]) {
    assert.ok(await locate(selector).evaluate(n => n.scrollWidth <= n.clientWidth), selector);
  }
  await press("Escape");
  assert.ok(await focused("#field-query"));
  await press("Escape");
  await press("Escape");
  assert.ok(await focused(".data-row"));
  await query.fill("审核人");
  assert.equal(await locate("#hit").textContent(), "0 / 0");

  const single = scoped(0, 40);
  single.column_scope.ignored_left = ["旧编号"];
  single.column_scope.ignored_right = [];
  await open(single, "41-to-40");
  assert.ok(await locate("#empty").isVisible());
  await snapshot("scope-empty-320");
  await click("#scope-open");
  assert.match(await locate("#scope-summary").textContent(), /40 对.*A 1 列.*B 0 列/);
  await scopeView.selectOption("ignored");
  assert.equal(await scopeRows.count(), 1);
  await press("Escape");
  assert.ok(await focused("#scope-open"));

  const widest = scoped(0, 16384);
  widest.column_scope.ignored_left = widest.column_scope.ignored_right = [];
  const longName = "📐".repeat(200) + " <button>一</button>";
  widest.column_scope.pairs[16383].right = longName;
  await open(widest, "widest");
  await click("#scope-open");
  await press("Control+f");
  assert.ok(await focused("#scope-query"));
  await scopeQuery.fill("商品属性161");
  await press("PageDown");
  assert.ok(await locate("#scope-next").isDisabled());
  await scopeQuery.fill("商品属性16199");
  assert.equal(await scopeRows.count(), 1);
  assert.equal(await locate("#scope-range").textContent(), "共 1 项");
  await press("Escape");
  await press("PageDown");
  assert.equal(await scopeRows.count(), 64);
  assert.match(await scopeRows.first().textContent(), /商品属性65/);
  assert.ok(await focused("#scope-query"));
  await scopeQuery.fill("商品属性16384");
  await click("#scope-list .expand");
  assert.equal(await locate("#scope-list textarea").inputValue(), longName);
  await page.emulateMedia({ forcedColors: "active" });
  await lineIcons();
  await snapshot("scope-wide-forced-320");
  assert.equal(await locate("#scope-list button").count(), 1);
  await click("#scope-close");

  // The ban on decorative glyphs applies only to the UI. Source text is data.
  const literal = String.fromCodePoint(0x1f680, 0x2192, 0x1f9fe);
  const original = sample(1);
  original.headers[2] = literal;
  original.rows[0].left.values[2] = original.rows[0].right.values[2] = literal;
  await page.setViewportSize({ width: 1024, height: 700 });
  await open(original, "literal");
  await query.fill(literal);
  assert.equal(await locate(".data-row").count(), 1);
  assert.deepEqual(await locate("#fields tr").nth(2).locator(".value").allTextContents(), [literal, literal, literal]);
  await locate("#changes-only").focus();
  await press("Space");
  assert.ok(await locate("#changes-only").isChecked());
  assert.equal(await locate("#fields tr").count(), 3);
  assert.ok(await locate("#changes-filter .icon:last-child").isVisible());
  await query.fill("");
  await snapshot("changes-forced");

  // Explicit gaps and real empty fields must remain distinct even if the
  // other record literally contains their labels.
  await open(irregular(), "short-records");
  const missing = locate('#fields tr[data-column="5"] td:last-child');
  const empty = locate('#fields tr[data-column="4"] td:last-child');
  assert.equal(await locate("#from").textContent(), "无对应记录");
  assert.equal(await locate("#key-value .missing").textContent(), "缺少字段");
  assert.equal(await missing.locator(".missing").textContent(), "缺少字段");
  assert.equal(await empty.locator(".empty").textContent(), "空值");
  assert.equal(await missing.locator("button, textarea, .value").count(), 0);
  assert.equal(await missing.locator(".field-state").evaluate(node => getComputedStyle(node).userSelect), "none");
  await snapshot("short-forced");
  await page.emulateMedia({ forcedColors: "none", colorScheme: "light" });
  await page.setViewportSize({ width: 1240, height: 760 });
  await snapshot("short-records");
  await click("#field-open");
  await locate("#field-query").fill("结算");
  assert.equal(await locate("#fields tr").count(), 1);
  assert.equal(await missing.locator(".missing").textContent(), "缺少字段");
  await click("#field-clear");
  await query.fill("空值 缺少字段");
  assert.equal(await locate(".data-row").count(), 1);
  assert.equal(await locate("#key-value .field-state").count(), 0);
  assert.equal(await locate('#fields tr[data-column="2"] td .value').textContent(), "空值");
  assert.equal(await locate("#fields .extra").textContent(), "额外字段 1");
  assert.equal(await locate('#fields tr[data-column="7"] .empty').textContent(), "空值");
  await snapshot("short-literals");
  await page.emulateMedia({ colorScheme: "dark" });
  await page.setViewportSize({ width: 320, height: 680 });
  await open(irregular(), "short-narrow");
  await locate(".data-row").first().click();
  assert.ok(await missing.isVisible());
  await snapshot("short-narrow");
  assert.deepEqual(errors, []);
  console.log("Offline report passed browser checks with 0–5,000 rows and up to 16,384 columns at 320–1,440 px.");
} finally {
  await browser.close();
  await rm(folder, { recursive: true, force: true });
}
