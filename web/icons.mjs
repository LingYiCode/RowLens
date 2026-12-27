// Regenerate the native icon containers from the same SVG used in the report.
import { readFile, writeFile } from "node:fs/promises";
import { crc32, deflateSync, inflateSync } from "node:zlib";
import { chromium } from "playwright-core";

// Chromium writes many small, fast-compressed IDAT chunks. Keep its exact
// pixels and color metadata, but pack the data once at build time.
function compactPng(source) {
  const data = [];
  let first, end;
  for (let at = 8; at < source.length; ) {
    const size = source.readUInt32BE(at);
    if (source.toString("ascii", at + 4, at + 8) === "IDAT") {
      first ??= at;
      end = at + size + 12;
      data.push(source.subarray(at + 8, end - 4));
    }
    at += size + 12;
  }
  const pixels = inflateSync(Buffer.concat(data));
  // Undo the Up filter when used for every row. Repeated solid colors
  // compress better without vertical prediction on this artwork.
  const stride = source.readUInt32BE(16) * 4 + 1;
  const rows = source.readUInt32BE(20);
  if (pixels.length === stride * rows &&
      Array.from({ length: rows }, (_, y) => pixels[y * stride]).every(filter => filter === 2)) {
    for (let start = 0; start < pixels.length; start += stride) {
      pixels[start] = 0;
      if (start) {
        for (let i = start + 1; i < start + stride; i++) pixels[i] += pixels[i - stride];
      }
    }
  }
  const compressed = deflateSync(pixels, { level: 9 });
  const chunk = Buffer.alloc(compressed.length + 12);
  chunk.writeUInt32BE(compressed.length);
  chunk.write("IDAT", 4);
  compressed.copy(chunk, 8);
  chunk.writeUInt32BE(crc32(chunk.subarray(4, -4)), chunk.length - 4);
  return Buffer.concat([source.subarray(0, first), chunk, source.subarray(end)]);
}

const assets = new URL("../assets/desktop/", import.meta.url);
const svg = await readFile(new URL("rowlens.svg", assets), "utf8");
const browser = await chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME } : { channel: "chrome" });
const sizes = [16, 20, 24, 28, 32, 40, 48, 64, 96, 128, 256];
const png = new Map();

try {
  const page = await browser.newPage({ offline: true });
  for (const size of [...sizes, 512, 1024]) {
    const data = await page.evaluate(async ({ size, svg }) => {
      const art = new DOMParser().parseFromString(svg, "image/svg+xml").documentElement;
      art.setAttribute("width", size);
      art.setAttribute("height", size);
      // Title bars and reports use a transparent outline. Only the OS
      // launcher gets an opaque backplate to work over arbitrary wallpaper.
      art.setAttribute("stroke", "#fff");
      const frame = art.querySelector("#rl-frame");
      frame.setAttribute("fill", "#0c7866");
      frame.setAttribute("stroke", "#0c7866");
      const rows = art.querySelector("#rl-rows");
      const check = art.querySelector("#rl-check");
      if (size <= 32) {
        rows.setAttribute("stroke-width", size <= 20 ? 6 : 5);
        check.setAttribute("stroke-width", size <= 20 ? 7 : 6);
        if (size <= 20) {
          // Leave one clear pixel between the check and the second row.
          rows.setAttribute("d", size === 16 ? "M14 14h12m12 0h12M14 26h12" : "M14.4 14.4H27.2M36.8 14.4H49.6M14.4 27.2H27.2");
          check.setAttribute("d", "M14 40l12 10 24-23");
        }
      }
      const image = new Image();
      image.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(new XMLSerializer().serializeToString(art));
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = size;
      canvas.getContext("2d").drawImage(image, 0, 0, size, size);
      return canvas.toDataURL().split(",")[1];
    }, { size, svg });
    png.set(size, compactPng(Buffer.from(data, "base64")));
  }
} finally {
  await browser.close();
}
await writeFile(new URL("rowlens.png", assets), png.get(256));

// Modern Windows accepts a set of PNGs indexed by ICONDIR.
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
