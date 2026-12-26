// Regenerate the native icon containers from the same SVG used in the report.
import { readFile, writeFile } from "node:fs/promises";
import { chromium } from "playwright-core";

const assets = new URL("../assets/desktop/", import.meta.url);
const svg = await readFile(new URL("rowlens.svg", assets), "utf8");
const browser = await chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: "chrome" });
const png = new Map();

try {
  const page = await browser.newPage({ offline: true });
  for (const size of [16, 24, 32, 48, 64, 128, 256, 512, 1024]) {
    const data = await page.evaluate(async ({ size, svg }) => {
      const image = new Image();
      image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg);
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = size;
      canvas.getContext("2d").drawImage(image, 0, 0, size, size);
      return canvas.toDataURL().split(",")[1];
    }, { size, svg });
    png.set(size, Buffer.from(data, "base64"));
  }
} finally {
  await browser.close();
}
await writeFile(new URL("rowlens.png", assets), png.get(256));

// Modern Windows accepts a set of PNGs indexed by ICONDIR.
const sizes = [16, 24, 32, 48, 64, 128, 256];
const directory = Buffer.alloc(6 + sizes.length * 16);
directory.writeUInt16LE(1, 2);
directory.writeUInt16LE(sizes.length, 4);
let offset = directory.length;
const icons = sizes.map((size, index) => {
  const p = 6 + index * 16;
  const data = png.get(size);
  directory[p] = directory[p + 1] = size % 256;
  directory.writeUInt16LE(1, p + 4);
  directory.writeUInt16LE(32, p + 6);
  directory.writeUInt32LE(data.length, p + 8);
  directory.writeUInt32LE(offset, p + 12);
  offset += data.length;
  return data;
});
await writeFile(new URL("rowlens.ico", assets), Buffer.concat([directory, ...icons]));

function chunk(tag, data) {
  const head = Buffer.alloc(8);
  head.write(tag, 0, "ascii");
  head.writeUInt32BE(8 + data.length, 4);
  return Buffer.concat([head, data]);
}
const formats = { icp4: 16, icp5: 32, icp6: 64, ic07: 128, ic08: 256, ic09: 512, ic10: 1024 };
const mac = Object.entries(formats).map(([name, size]) => chunk(name, png.get(size)));
await writeFile(new URL("rowlens.icns", assets), chunk("icns", Buffer.concat(mac)));
