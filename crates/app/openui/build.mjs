import { build } from "esbuild";
import { readFileSync, writeFileSync } from "node:fs";

// Inline only the catalog entries used by the read-only panel.
function messages(locale) {
  const catalog = JSON.parse(readFileSync("../../ui/locales/staff." + locale + ".json", "utf8"));
  const keys = ["demo", "empty", "empty_comparison", "empty_progress", "progress",
    "passed", "failed", "uncovered", "preferred", "alternative", "deferred", "done", "active", "pending"];
  return Object.fromEntries(keys.map(key => {
    const text = catalog["staff.openui." + key];
    if (!text) throw Error("Missing panel translation: " + locale + "/" + key);
    return [key, text];
  }));
}

const { outputFiles, metafile } = await build({
  entryPoints: ["panel.jsx"],
  format: "iife",
  target: "safari16",
  bundle: true,
  minify: true,
  charset: "utf8",
  // Let esbuild tree-shake Zod's unused locales and compiler. Its namespace
  // re-export would otherwise retain every locale in lang-core's named import.
  plugins: [{
    name: "zod-namespace",
    setup(builder) {
      builder.onLoad({ filter: /lang-core\/dist\/validation-.*\.mjs$/ }, ({ path }) => ({
        contents: readFileSync(path, "utf8").replace(
          'import { literal, object, z } from "zod/v4";',
          'import { literal, object } from "zod/v4"; import * as z from "zod/v4";',
        ),
      }));
    },
  }],
  write: false,
  metafile: true,
  jsx: "automatic",
  legalComments: "inline",
  define: {
    PANEL_COPY: JSON.stringify({ zh: messages("zh-CN"), en: messages("en") }),
    "process.env.NODE_ENV": '"production"',
    // Exclude optional server telemetry even if a host provides Node-like globals.
    "globalThis.fetch": "undefined",
  },
});

// The app embeds only panel.js, so carry the licenses with the actual bundle.
const packages = new Set();
for (const path of Object.keys(Object.values(metafile.outputs)[0].inputs)) {
  const name = path.match(/^node_modules\/((?:@[^/]+\/)?[^/]+)/)?.[1];
  if (name) packages.add(name);
}
const notices = new Map();
for (const name of [...packages].sort()) {
  const dir = "node_modules/" + name;
  const { version } = JSON.parse(readFileSync(dir + "/package.json"));
  const license = readFileSync(dir + "/LICENSE", "utf8").trim();
  const group = notices.get(license) ?? [];
  group.push(name + "@" + version);
  notices.set(license, group);
}
const licenses = [...notices].map(([license, group]) => group.join(", ") + "\n" + license);
const banner = "/*! Generated with npm run build\n" + licenses.join("\n\n") + "\n*/\n";
const bundle = banner + outputFiles[0].text;
if (process.argv.includes("--check")) {
  if (readFileSync("panel.js", "utf8") !== bundle) throw Error("Rebuild panel.js with npm run build");
} else {
  writeFileSync("panel.js", bundle);
}
