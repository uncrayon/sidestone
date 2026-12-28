// Turns design/tokens.json into src/tokens.css.
// Run with: npm run tokens
import { readFileSync, writeFileSync } from "node:fs";

const tokens = JSON.parse(readFileSync(new URL("../design/tokens.json", import.meta.url), "utf8"));
const css = (v) => (typeof v === "string" && /^\{.+\}$/.test(v) ? `var(--${v.slice(1, -1)})` : String(v));

const base = [], dark = [], light = [];
const add = (name, value) => {
  if (value && typeof value === "object") {
    dark.push([name, css(value.dark)]);
    light.push([name, css(value.light ?? value.dark)]);
  } else base.push([name, css(value)]);
};
for (const t of tokens.color.tokens) add(t.name, t.value);
for (const family of ["spacing", "radius", "shadow", "size", "opacity"])
  for (const t of tokens[family]?.tokens ?? []) add(t.name, t.value);
for (const [k, v] of Object.entries(tokens.type.families)) base.push([`font-${k}`, v]);

const block = (sel, rows, scheme) => `${sel} {\n${scheme ? `  color-scheme: ${scheme};\n` : ""}${rows.map(([n, v]) => `  --${n}: ${v};`).join("\n")}\n}\n`;
writeFileSync(
  new URL("../src/tokens.css", import.meta.url),
  `/* Generated from design/tokens.json by scripts/gen-tokens.mjs. Do not edit by hand. */\n` +
    block(":root, .go-dark, .go-light", base) +
    block(':root, [data-theme="dark"], .go-dark', dark, "dark") +
    block('[data-theme="light"], .go-light', light, "light"),
);
console.log(`tokens.css: ${base.length + dark.length} variables`);
