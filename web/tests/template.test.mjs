import { test } from "node:test";
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import assert from "node:assert/strict";

const report = readFileSync(new URL("../../assets/report/index.html", import.meta.url), "utf8");
test("exports one data slot, no network resources or runtime dependencies", () => {
  assert.equal(report.split("__ROWLENS_DATA__").length, 2);
  assert.ok(report.includes('<script id="rowlens-data" type="application/json">__ROWLENS_DATA__</script>'));
  assert.doesNotMatch(report, /<(?:script|link|img|iframe)[^>]*\s(?:src|href)=/i);
  assert.doesNotMatch(report, /\b(?:fetch|eval|XMLHttpRequest|WebSocket)\(|innerHTML|outerHTML|insertAdjacentHTML/);
});

test("restricts script and style execution to the exact embedded code", () => {
  assert.ok(report.includes("default-src 'none'"));
  assert.doesNotMatch(report, /unsafe-inline|unsafe-eval/);
  for (const element of ["style", "script"]) {
    const code = report.split('<' + element + '>')[1].split('</' + element + '>')[0];
    const digest = createHash("sha256").update(code).digest("base64");
    assert.ok(report.includes(element + "-src 'sha256-" + digest + "'"));
  }
});
