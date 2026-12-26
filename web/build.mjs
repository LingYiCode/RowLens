import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { build } from "esbuild";

const root = new URL("../", import.meta.url);
const output = new URL("assets/report/index.html", root);
const read = file => readFile(new URL(file, root), "utf8");
const hash = content => "sha256-" + createHash("sha256").update(content).digest("base64");
const bundle = async (entry, options) => {
  const result = await build({
    entryPoints: [entry], bundle: true, minify: true, charset: "utf8",
    write: false, legalComments: "none", target: ["chrome100", "firefox102", "safari15.5"],
    ...options,
  });
  return result.outputFiles[0].text.trim();
};

const [template, logo, style, app] = await Promise.all([
  read("web/template.html"), read("assets/desktop/rowlens.svg"),
  bundle("web/report.css"), bundle("web/report.ts", { format: "iife" }),
]);

// Only this exact script and stylesheet can run. The separate JSON slot is
// serialized by Rust at export time, and never treated as executable script.
const page = template
  .replace("{{STYLE_HASH}}", hash(style))
  .replace("{{SCRIPT_HASH}}", hash(app))
  .replace("{{STYLE}}", () => style)
  .replace("{{LOGO}}", () => logo.trim())
  .replace("{{APP}}", () => app);

if (page.split("__ROWLENS_DATA__").length !== 2 || /{{[A-Z_]+}}/.test(page)) {
  throw new Error("Report template must expose exactly one data slot.");
}
if (process.argv.includes("--check")) {
  if (page !== await readFile(output, "utf8")) throw new Error("Run npm run build to refresh the report.");
} else {
  await writeFile(output, page);
}
