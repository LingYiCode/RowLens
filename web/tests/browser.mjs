// Optional real-browser smoke test. Set CHROME to a local Chromium executable.
import { chromium } from "playwright-core";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { join } from "node:path";
import { tmpdir } from "node:os";
import assert from "node:assert/strict";
import { sample } from "./fixture.mjs";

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
      await page.screenshot({ path: join(process.env.ROWLENS_SHOTS, name + ".png") });
    }
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }

  const locate = selector => page.locator(selector);
  const click = selector => locate(selector).click();
  const press = key => page.keyboard.press(key);

  await open(sample(173), "demo");
  for (const width of [1440, 1024, 825, 390, 320]) {
    await page.setViewportSize({ width, height: 850 });
    await snapshot("demo-" + width);
    await locate(".data-row").first().click();
    if (width <= 840) {
      assert.ok(await locate("#sheet").isVisible());
      await snapshot("sheet-" + width);
      await press("Escape");
      await locate("#sheet").waitFor({ state: "hidden" });
    } else {
      assert.equal(await locate("#fields tr").count(), 7);
      await click("#changes-only");
      assert.equal(await locate("#fields tr").count(), 3);
      await click("#changes-only");
    }
  }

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
  await click(".category.all");
  await press("ArrowDown");
  assert.equal(await locate("#key-value").textContent(), "SO-240109 / 01");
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
  await click("#reset");
  assert.equal(await locate(".data-row").count(), 50);

  const full = sample(5000);
  full.total = 52000;
  full.truncated = true;
  await open(full, "limited");
  assert.ok(await locate("#notice").isVisible());
  assert.equal(await locate(".data-row").count(), 50);
  await locate("#query").fill("SO-245107");
  assert.equal(await locate(".data-row").count(), 1);

  const unsafe = '</script><img src="https://example.invalid/">\u0000\n$&\n<script>window.X = true</script>';
  const wide = sample(1);
  wide.headers.push(...Array.from({ length: 400 }, (_, i) => String(i)));
  wide.rows[0].left.values[0] = unsafe + "\n".repeat(50);
  wide.rows[0].right.values[2] = "中".repeat(40_000);
  wide.scope = "Changed";
  await open(wide, "wide");
  assert.equal(await locate(".category").count(), 1);
  assert.ok((await locate(".data-row").first().boundingBox()).height <= 60);
  assert.ok((await locate(".identity").boundingBox()).height <= 60);
  assert.equal(await locate("img").count(), 0);
  assert.equal(await page.evaluate(() => typeof window.X), "undefined");
  assert.ok((await locate("#fields").textContent()).includes(unsafe));
  await click(".expand");
  assert.equal((await locate(".raw").inputValue()).length, 40_000);
  await click(".expand");
  assert.equal(await locate("#fields tr").count(), 64);
  await click("#field-next");
  assert.equal(await locate("#field-range").textContent(), "字段 65–128 / 407");
  await click("#field-prev");
  assert.equal(await locate("#field-range").textContent(), "字段 1–64 / 407");
  await open(sample(0), "same");
  assert.ok(await locate("#empty").isVisible());
  assert.equal(await locate("#reset").isVisible(), false);
  assert.deepEqual(errors, []);
  console.log("Offline report passed browser checks with 0–5,000 rows at 320–1,440 px.");
} finally {
  await browser.close();
  await rm(folder, { recursive: true, force: true });
}
