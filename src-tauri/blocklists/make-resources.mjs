// Builds resources.json, the small scripts that blocklist rules refer to, from
// the source of uBlock Origin (GPL-3.0). Run again to update:
//   git clone --depth 1 --branch <version> https://github.com/gorhill/uBlock
//   node make-resources.mjs <path to that clone>
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const source = path.resolve(process.argv[2]);
const load = (file) => import(pathToFileURL(path.join(source, "src/js", file)));
const { builtinScriptlets } = await load("resources/scriptlets.js");
const { default: redirects } = await load("redirect-resources.js");

const base64 = (data) => Buffer.from(data).toString("base64");
const mimes = {
  ".js": "application/javascript", ".css": "text/css", ".html": "text/html", ".txt": "text/plain",
  ".json": "application/json", ".gif": "image/gif", ".png": "image/png", ".mp3": "audio/mp3",
  ".mp4": "video/mp4", ".xml": "text/xml",
};

const scriptlets = builtinScriptlets.map((s) => ({
  name: s.name,
  aliases: s.aliases ?? [],
  kind: { mime: s.name.endsWith(".fn") ? "fn/javascript" : "application/javascript" },
  content: base64(s.fn.toString()),
  dependencies: (s.dependencies ?? []).map((d) => (typeof d === "string" ? d : d.details.name)),
  // Only uBlock's own lists may use the powerful ones
  ...(s.requiresTrust ? { permission: 1 } : {}),
}));

const taken = new Set(scriptlets.flatMap((s) => [s.name, ...s.aliases]));
const files = [];
for (const [name, { alias = [] }] of redirects) {
  const file = path.join(source, "src/web_accessible_resources", name);
  const mime = mimes[path.extname(name)];
  if (taken.has(name) || !mime || !fs.existsSync(file)) continue;
  files.push({ name, aliases: [alias].flat().filter((a) => !taken.has(a)), kind: { mime }, content: base64(fs.readFileSync(file)) });
}

const all = [...scriptlets, ...files];
fs.writeFileSync(new URL("resources.json", import.meta.url), JSON.stringify(all));
console.log(`${scriptlets.length} scriptlets, ${files.length} files`);
