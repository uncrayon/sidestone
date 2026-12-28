// Builds src/lib/mock-data.json for the browser-only mock from KataGo analysis output and SGF files.
// node scripts/mock-data.mjs <analysis folder> <sgf folder>
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [analysis, sgfs] = process.argv.slice(2);
const LETTERS = "ABCDEFGHJKLMNOPQRST";
const round = (v, d = 1) => Number(v.toFixed(d));

function moves(file, size) {
  const text = readFileSync(join(sgfs, file), "latin1").replace(/C\[(?:\\.|[^\]\\])*\]/g, "");
  return [...text.matchAll(/(?:^|[^A-Z])([BW])\[([a-t]{0,2})\]/g)].map(([, color, at]) => {
    if (at === "" || at === "tt") return `${color}pass`;
    return color + LETTERS[at.charCodeAt(0) - 97] + (size - (at.charCodeAt(1) - 97));
  });
}

/** Ownership as one character a point: "0" is White's, "X" is Black's. */
const pack = (o) => o.map((v) => String.fromCharCode(48 + Math.round((v + 1) * 20))).join("");
const turn = (t, depth) => ({
  d: depth, s: round(t.rootInfo.scoreLead), w: round(t.rootInfo.winrate, 3), v: t.rootInfo.visits, e: round(t.rootInfo.scoreStdev),
  c: t.moveInfos.slice(0, 4).map((m) => [m.move, m.visits, round(m.winrate, 3), round(m.scoreLead), m.pv.slice(0, 6).join(" ")]),
  o: pack(t.ownership),
});

function analysed(name, file) {
  const quick = JSON.parse(readFileSync(join(analysis, `${name}.json`), "utf8"));
  const turns = Object.keys(quick).map(Number).sort((a, b) => a - b).map((n) => turn(quick[n], "quick"));
  for (const f of readdirSync(analysis)) {
    const m = new RegExp(`^deep-${name}-(\\d+)\\.json$`).exec(f);
    if (m) turns[Number(m[1])] = turn(JSON.parse(readFileSync(join(analysis, f), "utf8")), "checked");
  }
  return { moves: moves(file, 19), turns };
}

const out = {
  play: analysed("play", "ogs_19x19_two_passes_scored_nested.sgf"),
  shusaku: analysed("shusaku", "cwi_historic_shusaku_ear_reddening_1846-09-11.sgf"),
  shusaku128: { moves: moves("cwi_historic_shusaku_128.sgf", 19) },
  nine: { moves: moves("cwi_9x9_pro.sgf", 9) },
  bot9: { moves: moves("ogs_9x9_vs_bot_resign.sgf", 9) },
};
const file = new URL("../src/lib/mock-data.json", import.meta.url);
writeFileSync(file, JSON.stringify(out));
console.log(Object.entries(out).map(([k, v]) => `${k}: ${v.moves.length} moves`).join(", "));
