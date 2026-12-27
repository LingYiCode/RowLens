import { test } from "node:test";
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { crc32, inflateSync } from "node:zlib";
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

const asset = ext => readFileSync(new URL("../../assets/desktop/rowlens." + ext, import.meta.url));

test("the offline report embeds the desktop mark", () => {
  assert.ok(report.includes(asset("svg").toString().trim()));
});

test("report controls use line icons, without pictographs or CSS text icons", () => {
  // Check only the template, before Rust inserts unmodified source data.
  assert.doesNotMatch(report, /[\p{Extended_Pictographic}\p{Emoji_Presentation}\p{Private_Use}\u2190-\u21ff\u2300-\u23ff\u25a0-\u27bf\u2b00-\u2bff]/u);
  assert.doesNotMatch(report, /\bemoji\b|(?:^|[;{])content:\s*["'][^"']+/i);
  assert.doesNotMatch(report, /<(?:image|text|foreignObject)\b|(?:^|[;{])fill:(?!none\b)/i);
});

test("both palettes meet text and control contrast thresholds", () => {
  const css = readFileSync(new URL("../report.css", import.meta.url), "utf8");
  const luminance = hex => {
    if (hex.length === 3) hex = [...hex].map(c => c + c).join("");
    const rgb = hex.match(/../g).map(s => parseInt(s, 16) / 255);
    const [r, g, b] = rgb.map(n => n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  for (const rule of [":root", ':root[data-theme="dark"]']) {
    const body = css.split(rule + " {")[1].split("}")[0];
    const colors = new Map([...body.matchAll(/--([\w-]+): #([a-f0-9]+)/g)].map(([, name, hex]) => [name, luminance(hex)]));
    const contrast = (fg, bg, minimum = 4.5) => {
      const [a, b] = [colors.get(fg), colors.get(bg)];
      const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
      assert.ok(ratio >= minimum, `${rule} ${fg} on ${bg} = ${ratio}`);
    };
    for (const bg of ["paper", "canvas", "selected", "hover"]) {
      for (const fg of ["ink", "text", "muted", "jade", "purple"]) contrast(fg, bg);
      contrast("control", bg, 3);
    }
    for (const [fg, bg] of [["jade", "mint"], ["purple", "lilac"], ["red", "rose"], ["amber", "sand"],
      ["old-ink", "old-fill"], ["new-ink", "new-fill"], ["on-jade", "jade"], ["on-jade", "jade-hover"]]) {
      contrast(fg, bg);
    }
  }
});

function checkPng(bytes, size) {
  assert.equal(bytes.toString("hex", 0, 8), "89504e470d0a1a0a");
  assert.equal(bytes.readUInt32BE(16), size);
  assert.equal(bytes.readUInt32BE(20), size);
  const chunks = [];
  for (let i = 8; i < bytes.length; ) {
    const end = i + 8 + bytes.readUInt32BE(i);
    assert.equal(crc32(bytes.subarray(i + 4, end)), bytes.readUInt32BE(end));
    if (bytes.toString("ascii", i + 4, i + 8) === "IDAT") chunks.push(bytes.subarray(i + 8, end));
    i = end + 4;
  }
  assert.equal(inflateSync(Buffer.concat(chunks)).length, size * (1 + size * 4));
}

test("Windows includes pixel-sized frames for scaled title bars and taskbars", () => {
  const ico = asset("ico");
  assert.equal(ico.readUInt16LE(2), 1);
  const sizes = [];
  for (let i = 0; i < ico.readUInt16LE(4); i++) {
    const entry = 6 + 16 * i;
    const size = ico[entry] || 256;
    const offset = ico.readUInt32LE(entry + 12);
    const frame = ico.subarray(offset, offset + ico.readUInt32LE(entry + 8));
    checkPng(frame, size);
    if (size === 256) assert.ok(frame.equals(asset("png")));
    sizes.push(size);
  }
  assert.deepEqual(sizes, [16, 20, 24, 28, 32, 40, 48, 64, 96, 128, 256]);
});

test("macOS includes all seven image sizes and shares the Linux 256px frame", () => {
  const icns = asset("icns");
  assert.equal(icns.toString("ascii", 0, 4), "icns");
  assert.equal(icns.readUInt32BE(4), icns.length);
  const sizes = { icp4: 16, icp5: 32, icp6: 64, ic07: 128, ic08: 256, ic09: 512, ic10: 1024 };
  for (let i = 8; i < icns.length; ) {
    const tag = icns.toString("ascii", i, i + 4);
    const end = i + icns.readUInt32BE(i + 4);
    const frame = icns.subarray(i + 8, end);
    checkPng(frame, sizes[tag]);
    if (tag === "ic08") assert.ok(frame.equals(asset("png")));
    delete sizes[tag];
    i = end;
  }
  assert.deepEqual(sizes, {});
});
