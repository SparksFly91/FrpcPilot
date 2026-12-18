#!/usr/bin/env node
// 把 scripts/locales/*.json 合并生成 rust-i18n v4 单文件格式 locales/app.yml。
// 用法：node scripts/i18n-json-to-yml.mjs（或 bun scripts/i18n-json-to-yml.mjs）

import { readdirSync, readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const root = resolve(__dirname, "..");
const sourceDir = join(__dirname, "locales");
const outputFile = join(root, "locales", "app.yml");

const LOCALE_ORDER = ["zh-CN", "zh-TW", "en-US", "ja-JP", "de-DE", "fr-FR", "es-ES"];

function flatten(value, prefix, out) {
  if (value !== null && typeof value === "object" && !Array.isArray(value)) {
    for (const [key, child] of Object.entries(value)) {
      const next = prefix ? `${prefix}.${key}` : key;
      flatten(child, next, out);
    }
  } else {
    out[prefix] = value === null || value === undefined ? "" : String(value);
  }
}

const files = readdirSync(sourceDir).filter((name) => name.endsWith(".json"));
const locales = {};
for (const file of files) {
  const locale = file.replace(/\.json$/i, "");
  const json = JSON.parse(readFileSync(join(sourceDir, file), "utf8"));
  const flat = {};
  flatten(json, "", flat);
  locales[locale] = flat;
}

const ordered = [
  ...LOCALE_ORDER.filter((locale) => locale in locales),
  ...Object.keys(locales).filter((locale) => !LOCALE_ORDER.includes(locale)).sort(),
];

const allKeys = [];
const seen = new Set();
for (const locale of ordered) {
  for (const key of Object.keys(locales[locale])) {
    if (!seen.has(key)) {
      seen.add(key);
      allKeys.push(key);
    }
  }
}
allKeys.sort();

// v1 JSON 使用 {name} 占位符；rust-i18n v4 需要 %{name} 才会在 t!("...", name = ...) 中替换。
const interpolate = (value) => value.replace(/\{([a-zA-Z_][a-zA-Z0-9_]*)\}/g, "%{$1}");
const quote = (value) => JSON.stringify(interpolate(String(value)));
const lines = ["_version: 2"];
for (const key of allKeys) {
  lines.push(`${quote(key)}:`);
  for (const locale of ordered) {
    const value = locales[locale][key];
    if (value === undefined) continue;
    lines.push(`  ${quote(locale)}: ${quote(value)}`);
  }
}
lines.push("");

mkdirSync(dirname(outputFile), { recursive: true });
writeFileSync(outputFile, lines.join("\n"), "utf8");
console.log(`generated ${outputFile} (${allKeys.length} keys, ${ordered.length} locales)`);
