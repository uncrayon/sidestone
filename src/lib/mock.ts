// A stand-in for the Rust side, for working on the interface in a plain browser. Loaded only by the
// development server (see backend.ts). The two long games carry real KataGo output.
// Open with ?at=98, ?at=230, ?game=shusaku, ?game=two, ?first or ?included to start somewhere else.
import data from "./mock-data.json";
import type { Backend } from "./backend";
import { emptyBoard, groupAt, handicapPoints, lead, other, place, toPoint, toXY, type Stones } from "./board";
import type {
  AiProvider, Analysis, Area, Color, DownloadProgress, EngineStatus, GameInfo, GameView, GroupFact, Hint, HintStep, LibraryGame,
  LibraryPage, LibraryQuery, MoveItem, NewGame, Note, OgsGame, Pack, Phase, PositionFacts, Review, Settings, ThreadEntry, Verdict, UpdateStatus,
} from "./types";

type Turn = (typeof data.play.turns)[number];
type Handler = (payload: never) => void;
interface Node { parent: number; color: Color; point: string; board: Stones; ko: string | null; captured: { black: number; white: number }; next: number[]; depth: number; verdict: Verdict | null; loss: number | null; score: number | null; key: boolean }
interface Game { id: string; kind: "play" | "record"; info: GameInfo; you: Color | null; twoPeople?: boolean; opponent: string | null; nodes: Node[]; main: Set<number>; at: number; turns: Turn[]; thread: ThreadEntry[]; ended: boolean; result: string | null; saved: boolean }

const params = new URLSearchParams(location.search);
const handlers = new Map<string, Set<Handler>>();
const emit = (event: string, payload: unknown) => handlers.get(event)?.forEach((h) => (h as (p: unknown) => void)(structuredClone(payload)));
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const uid = () => Math.random().toString(36).slice(2, 10);

const info = (over: Partial<GameInfo>): GameInfo => ({ black: "You", white: "Sidestone", blackRank: "12k", whiteRank: "10k", date: "2026-12-28", event: "", place: "", result: "", rules: "japanese", komi: 6.5, size: 19, handicap: 0, assumed: [], extra: {}, ...over });

// --- settings, engine, models ---
let settings: Settings = {
  theme: "system", coach: "mistakes", mistakePoints: 6, blunderPoints: 12, offerTakeBack: true,
  layers: { territory: true, opportunities: true, danger: true, bestMoves: false, mistakes: true, moveNumbers: false, coordinates: true },
  layersWhilePlaying: "hint", phaseNotices: true, pauseWhileTyping: true, replaySeconds: 3, stopAtKeyMoves: true, level: "12k", lookForUpdates: true,
  engine: { path: null, config: null, quickNetwork: null, strongNetwork: null, humanNetwork: null, checkedVisits: 40, judging: "automatic", threads: 4 },
  ai: { provider: "claude", model: null, explainNotes: true },
};
// A newer version with ?update: "hand" is one to install by hand, "ready" one that is downloaded.
const newer = params.get("update");
const update: UpdateStatus = {
  lookedAt: Math.floor(Date.now() / 1000) - 3600,
  found: newer === null ? null : {
    version: "9.9.0", page: "https://github.com/uncrayon/sidestone/releases", byItself: newer !== "hand", ready: newer === "ready",
    file: newer === "hand" ? { name: "Sidestone_9.9.0_amd64.deb", url: "https://github.com/uncrayon/sidestone/releases", bytes: 8_037_286 } : { name: "Sidestone_9.9.0_aarch64.dmg", url: "https://github.com/uncrayon/sidestone/releases", bytes: 15_245_459 },
    notes: "## Download\n\n- not shown\n\n## New\n\n- **Follow one group.** Choose a group and see how it did through the whole game.\n- **Three moves to look at again.** The review ends with the moves that teach you the most.\n\n## Repaired\n\n- The replay could stop at a capture of a single stone.",
  },
};
// As in crates/engine/src/assets.rs, for Linux without a graphics card.
const KATAGO = "KataGo by David J Wu and contributors, MIT licence";
const NETWORK = "KataGo network by David J Wu, KataGo Neural Network License (MIT terms)";
const engine: EngineStatus = {
  state: params.has("first") ? "missing" : "ready", version: "1.19.0", backend: "Eigen AVX2", message: null,
  assets: [
    { id: "engine-opencl", kind: "engine", role: "engine", name: "KataGo for graphics cards", text: "Fastest. Needs a graphics card with an OpenCL driver. The first start tunes the card and can take several minutes.", bytes: 43_872_420, installed: false, available: true, reason: null, recommended: false, terms: KATAGO },
    { id: "engine-cpu-avx2", kind: "engine", role: "engine", name: "KataGo for recent processors", text: "Runs without a graphics card. Works on most computers made since 2014.", bytes: 43_073_282, installed: true, available: true, reason: null, recommended: true, terms: KATAGO },
    { id: "engine-cpu", kind: "engine", role: "engine", name: "KataGo for older processors", text: "Runs on any 64-bit computer. The slowest choice.", bytes: 43_020_098, installed: false, available: true, reason: null, recommended: false, terms: KATAGO },
    { id: "network-quick", kind: "network", role: "quick", name: "Quick network", text: "Draws the score graph and the territory at once. Small and rough: it never blames a move.", bytes: 4_967_720, installed: true, available: true, reason: null, recommended: true, terms: NETWORK },
    { id: "network-strong", kind: "network", role: "strong", name: "Strong network", text: "Judges your moves. Needed for mistakes, hints and reviews. Without a graphics card it takes a few seconds a move, and a whole game takes many minutes.", bytes: 97_898_094, installed: true, available: true, reason: null, recommended: true, terms: NETWORK },
    { id: "network-human", kind: "network", role: "human", name: "Human network", text: "Plays like a person of the rank you choose, from 20 kyu to 9 dan. Needed to play against a rank.", bytes: 99_066_230, installed: false, available: true, reason: null, recommended: true, terms: NETWORK },
  ],
};
engine.humanAvailable = false;
engine.judging = { light: true, seconds: 4.1 };
// ?included: as on a Mac, with KataGo and the quick network inside the app.
if (params.has("included")) {
  engine.assets = engine.assets.filter((a) => a.id !== "engine-opencl" && a.id !== "engine-cpu");
  for (const a of engine.assets.slice(0, 2)) Object.assign(a, { included: true, available: false, installed: true });
  Object.assign(engine.assets[0], { id: "engine-included", name: "KataGo", text: "The Go engine that judges every move. It came with Sidestone.", bytes: 10_882_992 });
  engine.assets[2].installed = false;
  Object.assign(engine, { state: "ready", backend: "Metal", checkedAvailable: false });
} else if (params.has("first")) for (const a of engine.assets) a.installed = false;
const providers: AiProvider[] = [
  { id: "claude", name: "Claude", kind: "plan", state: "ready", detail: "Uses your Claude plan through Claude Code", models: [{ id: "sonnet", name: "Claude Sonnet" }, { id: "opus", name: "Claude Opus" }, { id: "haiku", name: "Claude Haiku" }] },
  { id: "codex", name: "ChatGPT", kind: "plan", state: "signedOut", detail: "Uses your ChatGPT plan. Run `codex login` in a terminal to sign in.", models: [] },
  { id: "aistudio", name: "Google AI Studio", kind: "key", state: "noKey", detail: null, models: [], keyUrl: "https://aistudio.google.com/apikey" },
  { id: "openrouter", name: "OpenRouter", kind: "key", state: "noKey", detail: null, models: [], keyUrl: "https://openrouter.ai/settings/keys" },
  { id: "deepseek", name: "DeepSeek", kind: "key", state: "noKey", detail: null, models: [], keyUrl: "https://platform.deepseek.com/api_keys" },
  { id: "local", name: "Local or other address", kind: "key", state: "missing", detail: "No model server was found on this computer. Start Ollama or LM Studio, or give an address.", models: [] },
];

// --- games ---
const root = (size: number, handicap: number): Node => {
  let board = emptyBoard(size);
  for (const p of handicapPoints(size, handicap)) board = place(board, size, "black", p)!.board;
  return { parent: -1, color: "white", point: "pass", board, ko: null, captured: { black: 0, white: 0 }, next: [], depth: 0, verdict: null, loss: null, score: null, key: false };
};
function append(g: Game, from: number, color: Color, point: string): number | null {
  const p = g.nodes[from];
  const known = p.next.find((n) => g.nodes[n].point === point && g.nodes[n].color === color);
  if (known !== undefined) return known;
  if (point !== "pass" && point === p.ko) return null;
  const put = place(p.board, g.info.size, color, point);
  if (!put) return null;
  const captured = { ...p.captured };
  captured[color] += put.captured.length;
  g.nodes.push({ parent: from, color, point, board: put.board, ko: put.ko, captured, next: [], depth: p.depth + 1, verdict: null, loss: null, score: null, key: false });
  p.next.push(g.nodes.length - 1);
  return g.nodes.length - 1;
}
function make(id: string, kind: Game["kind"], gi: GameInfo, moves: string[], turns: Turn[], upTo = moves.length): Game {
  const g: Game = { id, kind, info: gi, you: kind === "play" ? "black" : null, opponent: kind === "play" ? "plays like 10 kyu" : null, nodes: [root(gi.size, gi.handicap)], main: new Set([0]), at: 0, turns, thread: [], ended: kind === "record", result: gi.result || null, saved: true };
  let at = 0;
  for (const m of moves.slice(0, upTo)) {
    const n = append(g, at, m[0] === "B" ? "black" : "white", m.slice(1));
    if (n === null) break;
    g.main.add(n);
    at = n;
  }
  g.at = at;
  const smooth = (i: number) => {
    const near = turns.slice(Math.max(0, i - 2), i + 3);
    return near.reduce((sum, t) => sum + t.s, 0) / near.length;
  };
  for (const n of g.main) if (turns.length) g.nodes[n].score = Number(smooth(g.nodes[n].depth).toFixed(1));
  return g;
}
const judge = (g: Game, move: number, verdict: Verdict, loss: number, key = true) => {
  const n = [...g.main].find((i) => g.nodes[i].depth === move);
  if (n !== undefined) Object.assign(g.nodes[n], { verdict, loss, key });
};

const S14: Note = {
  moveNumber: 99, verdict: "mistake", title: "You played S14",
  text: "[[S14]] makes the right side solid, but it was already safe. It leaves a cutting point: your four stones there are not connected to the top.",
  sources: [{ kind: "engine", label: "KataGo · B+12.9 to B+3.7" }, { kind: "board", label: "Cutting point" }],
};
function playGame(at: number): Game {
  const g = make("play", "play", info({}), data.play.moves, data.play.turns, at);
  judge(g, 97, "good", 0.4, false);
  judge(g, 99, "mistake", 9.2);
  judge(g, 123, "mistake", 6.1);
  judge(g, 142, "best", 0);
  if (at === 99) {
    g.thread = [
      { id: "n97", kind: "note", moveNumber: 97, note: { moveNumber: 97, verdict: "good", title: "", text: "[[S15]] blocks White at the edge.", sources: [] }, canTakeBack: false },
      { id: "n99", kind: "note", moveNumber: 99, note: S14, canTakeBack: true },
      { id: "q1", kind: "question", moveNumber: 99, text: "Why isn't my right side connected? It looks solid." },
      { id: "a1", kind: "answer", moveNumber: 99, model: "Claude · your plan", status: "done", error: null, dropped: 0, sources: [], text: ANSWERS[0].text },
    ];
  }
  if (at === 230) g.thread = [
    { id: "n230", kind: "note", moveNumber: 230, canTakeBack: false, note: { moveNumber: 230, verdict: null, title: "The endgame has started", text: "Every group on the board is settled now. From here the game is about borders: close the ones worth most, and prefer moves your opponent has to answer.", sources: [{ kind: "engine", label: "KataGo · W+1.1" }] } },
  ];
  return g;
}
/** The same moves, played by two people at this computer. White's last one was answered before its check was done. */
function twoGame(): Game {
  const g = make("two", "play", twoInfo, data.play.moves, data.play.turns, 99);
  Object.assign(g, { you: null, opponent: null, twoPeople: true });
  judge(g, 57, "blunder", 13.4);
  judge(g, 98, "mistake", 7.3);
  judge(g, 99, "mistake", 9.2);
  g.thread = [
    { id: "t48", kind: "note", moveNumber: 48, canTakeBack: false, note: { moveNumber: 48, verdict: null, title: "The middle game has started", text: "The corners are settled and the groups have met. Each side should look after its own weak groups first, then lean on the other's.", sources: [{ kind: "engine", label: "KataGo · B+6.2" }] } },
    { id: "t98", kind: "note", moveNumber: 98, canTakeBack: true, note: { ...S14, moveNumber: 98, title: `White played ${data.play.moves[97].slice(1)}`, text: "This move takes points White already had. It leaves the cut on the right side open for Black.", sources: [{ kind: "engine", label: "KataGo · B+5.6 to B+12.9" }] } },
    { id: "t99", kind: "note", moveNumber: 99, canTakeBack: true, note: S14_TWO },
  ];
  return g;
}
const twoInfo = info({ black: "Anna", white: "Ben", blackRank: "", whiteRank: "" });
const S14_TWO: Note = { ...S14, title: "Black played S14", text: "[[S14]] makes the right side solid, but it was already safe. It leaves a cutting point: Black's four stones there are not connected to the top." };
const shusakuInfo = info({ black: "Yasuda Shusaku", white: "Inoue Gennan Inseki", blackRank: "4d", whiteRank: "8d", date: "1846-09-11", result: "B+2", komi: 0, assumed: ["rules"] });
function shusakuGame(): Game {
  const g = make("shusaku", "record", shusakuInfo, data.shusaku.moves, data.shusaku.turns);
  g.at = [...g.main].find((n) => g.nodes[n].depth === 127)!;
  judge(g, 127, "good", 0.9);
  g.thread = [{ id: "s127", kind: "note", moveNumber: 127, canTakeBack: false, note: { moveNumber: 127, verdict: null, title: "Black K11", text: "One stone in the open centre that faces four directions: it helps the four stones below, leans on White's right side, and limits the top.", sources: [{ kind: "engine", label: "KataGo · B+0.9 to W+0.4" }, { kind: "board", label: "No contact with any stone" }] } }];
  return g;
}

const ANSWERS = [
  { about: /connect|solid|save/i, sources: [], dropped: 0, text: "It is solid inside, but its only way out to [[R17]] runs through the empty point [[R16]]. White has stones at [[Q15]] and [[R15]] right next to it, so one White move closes the door.\n\nA quick test: find the empty point both sides want. If your opponent's move there splits you, it is a cut. [[model]]" },
  { about: /ahead|win|score|count/i, sources: [{ kind: "engine" as const, label: "40 visits" }], dropped: 1, text: "Black has more points on the board, and White's komi does not make up for it.\n\nThe lead rests on the right side. If that group gets into trouble, the lead goes with it. [[model]]" },
  { about: /./, sources: [{ kind: "engine" as const, label: "40 visits" }, { kind: "board" as const, label: "Read from the board" }], dropped: 0, text: "Look at which groups still need a move. A group that can be cut or surrounded comes before any open area.\n\n**Safety first, then size.** When everything is settled, take the largest border that is left. [[model]]" },
];

let game: Game | null = params.has("first") || params.has("empty") ? null : params.get("game") === "shusaku" ? shusakuGame() : params.get("game") === "two" ? twoGame() : playGame(Number(params.get("at") ?? 99));
let answering: { id: string; stop: boolean } | null = null;

const phaseOf = (n: number, size: number): Phase => (n < size * 2.5 ? "opening" : n < size * 11.2 ? "middle" : "endgame");
/** The stored analysis for this node, or the last one before it when a new move was tried. */
function turnFor(g: Game): { turn: Turn; exact: boolean } | null {
  let at = g.at;
  while (!g.main.has(at)) at = g.nodes[at].parent;
  const turn = g.turns[g.nodes[at].depth];
  return turn ? { turn, exact: at === g.at } : null;
}
function analysisOf(g: Game): Analysis | null {
  const t = turnFor(g);
  if (!t) return null;
  const { turn } = t;
  const { board } = g.nodes[g.at];
  const size = g.info.size;
  const color = toPlay(g);
  const best = turn.c.length ? (turn.c[0][3] as number) : turn.s;
  const candidates = turn.c
    .filter((c) => place(board, size, color, c[0] as string))
    .map((c) => ({ point: c[0] as string, visits: c[1] as number, winrate: c[2] as number, score: c[3] as number, loss: Math.max(0, (best - (c[3] as number)) * (color === "black" ? 1 : -1)), pv: (c[4] as string).split(" ") }));
  return {
    depth: t.exact ? (turn.d as "quick" | "checked") : "quick", network: turn.d === "checked" ? "b18c384nbt" : "b6c96", visits: turn.v, winrate: turn.w, score: turn.s, scoreStdev: turn.e, candidates,
    ownership: [...turn.o].map((c) => (c.charCodeAt(0) - 48) / 20 - 1), ownershipStdev: [],
  };
}
const toPlay = (g: Game): Color => (g.at === 0 ? (g.info.handicap ? "white" : "black") : other(g.nodes[g.at].color));

const NAMED: Record<number, Area[]> = {
  98: [
    { label: "A", name: "Upper right", center: "R16", radius: 1, text: "Urgent. Both players want the same point here.", value: 9 },
    { label: "B", name: "Lower side", center: "N3", radius: 1.3, text: "Big. White's stones there are thin.", value: 5 },
    { label: "C", name: "Upper left", center: "E17", radius: 1.3, text: "Big. The corner is not settled yet.", value: 4 },
  ],
  230: [
    { label: "A", name: "Right side", center: "Q5", radius: 1, text: "Joins or reduces the lower right", value: 2 },
    { label: "B", name: "Lower side", center: "P2", radius: 1, text: "Edge move that threatens more", value: 2 },
    { label: "C", name: "Upper side", center: "P19", radius: 1, text: "Last points at the top", value: 1 },
  ],
};
function areaName(point: string, size: number): string {
  const { x, y } = toXY(point, size)!;
  const col = x < size / 3 ? "left" : x >= (size * 2) / 3 ? "right" : "";
  const row = y < size / 3 ? "Upper" : y >= (size * 2) / 3 ? "Lower" : "";
  return row ? `${row} ${col || "side"}` : col ? `${col === "left" ? "Left" : "Right"} side` : "Centre";
}
function groupsOf(g: Game, a: Analysis | null): GroupFact[] {
  const { board } = g.nodes[g.at];
  const size = g.info.size;
  const name = (i: number) => toPoint(i % size, Math.floor(i / size), size);
  const seen = new Set<number>();
  const out: GroupFact[] = [];
  for (let i = 0; i < board.length; i++) {
    if (board[i] === "." || seen.has(i)) continue;
    const { stones, liberties } = groupAt(board, i, size);
    stones.forEach((s) => seen.add(s));
    if (liberties.length !== 1) continue;
    const color: Color = board[i] === "X" ? "black" : "white";
    if (a && (a.ownership[i] > 0) !== (color === "black")) continue;
    out.push({ color, stones: stones.map(name), liberties: liberties.map(name), status: "atari", text: `${stones.length === 1 ? "This stone" : `These ${stones.length} stones`} can be captured at ${name(liberties[0])}.` });
  }
  if ((g.id === "play" || g.id === "two") && g.nodes[g.at].depth === 99) out.unshift({ color: "black", stones: ["R14", "R13", "S15", "S14"], liberties: ["R16"], status: "weak", text: `${g.you ? "Your" : "Black's"} four stones on the right lose their link to the top if White plays R16.` });
  return out;
}
function factsOf(g: Game, a: Analysis | null): PositionFacts {
  const n = g.nodes[g.at];
  const size = g.info.size;
  const phase: Phase = g.ended && g.kind === "play" ? "finished" : phaseOf(n.depth, size);
  let black: number | null = null;
  if (a) {
    black = n.captured.black;
    a.ownership.forEach((o, i) => { if (o > 0.45 && n.board[i] !== "X") black! += n.board[i] === "O" ? 2 : 1; });
  }
  const seen = new Set<string>();
  const areas = (g.turns.length && NAMED[n.depth] && g.main.has(g.at) && g.id === "play" ? NAMED[n.depth] : (a?.candidates ?? []).flatMap((c): Area[] => {
    const name = c.point === "pass" ? "" : areaName(c.point, size);
    if (!name || seen.has(name)) return [];
    seen.add(name);
    return [{ label: "ABC"[seen.size - 1], name, center: c.point, radius: 1.3, text: seen.size === 1 ? "The largest open area for the side to move." : `About ${Math.max(1, Math.round(c.loss))} points smaller.`, value: 0 }];
  })).slice(0, 3);
  return {
    moveNumber: n.depth, toPlay: toPlay(g), phase, depth: a?.depth ?? null, score: a?.score ?? null, winrate: a?.winrate ?? null,
    phaseText: phase === "opening" ? "Corners first, then the sides." : phase === "middle" ? "Large fights are still open. The biggest move on the board is worth about 9 points." : phase === "endgame" ? "Endgame since move 214. No move left is worth more than about 2 points." : "The game is over.",
    blackPoints: black, whitePoints: black === null || !a ? null : Math.max(0, Math.round(black - a.score)), opportunities: areas, groups: groupsOf(g, a),
  };
}
function path(g: Game): number[] {
  const back: number[] = [];
  for (let at = g.at; at > 0; at = g.nodes[at].parent) back.unshift(at);
  for (let at = g.at; g.nodes[at].next.length; ) back.push((at = g.nodes[at].next.find((n) => g.main.has(n)) ?? g.nodes[at].next[0]));
  return back;
}
let thinking = false;
let revision = 0;
function view(g: Game): GameView {
  const n = g.nodes[g.at];
  const a = analysisOf(g);
  // The two newest moves can go, as in game.rs.
  const tip = g.nodes[Math.max(...g.main)].depth;
  if (g.twoPeople) for (const t of g.thread) if (t.kind === "note") t.canTakeBack = !g.ended && t.note.verdict !== null && t.moveNumber > tip - 2;
  const line: MoveItem[] = path(g).map((i) => {
    const m = g.nodes[i];
    return { node: i, number: m.depth, color: m.color, point: m.point, verdict: m.verdict ?? (m.score === null ? null : "good"), loss: m.loss, scoreAfter: m.score, key: m.key };
  });
  return structuredClone({
    id: g.id, kind: g.kind, saved: g.saved, info: g.info, you: g.you, twoPeople: !!g.twoPeople, opponent: g.opponent, node: g.at, moveNumber: n.depth, lineLength: line.length,
    board: n.board, toPlay: toPlay(g), lastMove: g.at ? n.point : null, koPoint: n.ko, captures: n.captured, line, variation: !g.main.has(g.at),
    analysis: a, facts: factsOf(g, a), thinking, ended: g.ended, result: g.result, thread: g.thread, revision: ++revision,
  });
}
const need = (): Game => {
  if (!game) throw "There is no open game. Start a new one first.";
  return game;
};
const changed = () => game && emit("game://changed", view(game));

async function reply(g: Game) {
  thinking = true;
  await wait(700);
  if (game !== g || g.ended) return;
  thinking = false;
  const from = g.at;
  const color = toPlay(g);
  const known = g.id === "play" && g.main.has(from) ? data.play.moves[g.nodes[from].depth]?.slice(1) : undefined;
  const board = g.nodes[from].board;
  const size = g.info.size;
  const free = [...board].map((_, i) => toPoint(i % size, Math.floor(i / size), size)).filter((p) => {
    const { x, y } = toXY(p, size)!;
    return x > 1 && y > 1 && x < size - 2 && y < size - 2 && place(board, size, color, p);
  });
  const point = (known && place(board, size, color, known) ? known : undefined) ?? analysisOf(g)?.candidates[0]?.point ?? free[Math.floor(Math.random() * free.length)] ?? "pass";
  const n = append(g, from, color, point);
  if (n !== null) {
    g.main.add(n);
    g.nodes[n].score = g.turns[g.nodes[n].depth]?.s ?? null;
    g.at = n;
  }
  changed();
}

const hints: Record<HintStep, (g: Game) => Hint> = {
  area: (g) => {
    const area = view(g).facts!.opportunities[0] ?? null;
    return { step: "area", area, point: null, pv: [], sources: [], text: area ? `Look at the **${area.name.toLowerCase()}** first. ${g.nodes[g.at].depth === 98 ? "There is one empty point that decides whether your stones there are one group or two." : "It is worth more than anything else on the board."}` : "Nothing stands out here. Any sound move will do." };
  },
  idea: (g) => ({ ...hints.area(g), step: "idea", text: g.you ? "Ask what your opponent would play there. If their move splits or shrinks your stones, take that point yourself." : `Ask what ${toPlay(g) === "black" ? "White" : "Black"} would play there. A move that splits or shrinks a group is often the point for both sides.` }),
  move: (g) => {
    const a = analysisOf(g);
    const c = a?.candidates[0];
    return { step: "move", area: null, point: c?.point ?? null, pv: c?.pv ?? [], sources: a ? [{ kind: "engine", label: `KataGo · ${lead(a.score)}` }] : [], text: c ? `[[${c.point}]] is the move the engine likes best here.` : "The engine has no move for this position yet." };
  },
};

// --- library ---
const thumb = (moves: string[], size: number, upTo: number) => {
  let board = emptyBoard(size);
  for (const m of moves.slice(0, upTo)) board = place(board, size, m[0] === "B" ? "black" : "white", m.slice(1))?.board ?? board;
  return board;
};
const twoShelf: LibraryGame = { id: "two", shelf: "local", info: twoInfo, moves: 99, added: "2026-12-29", collection: null, thumb: thumb(data.play.moves, 19, 99), analysed: true, unfinished: true };
let shelf: LibraryGame[] = [
  ...(params.get("game") === "two" ? [twoShelf] : []),
  { id: "play", shelf: "local", info: info({}), moves: 99, added: "2026-12-28", collection: null, thumb: thumb(data.play.moves, 19, 99), analysed: true, unfinished: true },
  { id: "bot9", shelf: "local", info: info({ size: 9, date: "2026-12-22", result: "B+R", whiteRank: "15k" }), moves: 36, added: "2026-12-22", collection: "To study", thumb: thumb(data.bot9.moves, 9, 36), analysed: true, unfinished: false },
  { id: "shusaku", shelf: "downloaded", info: shusakuInfo, moves: 325, added: "2026-12-27", collection: "Shusaku", thumb: thumb(data.shusaku.moves, 19, 60), analysed: true, unfinished: false },
  { id: "shusaku128", shelf: "downloaded", info: { ...shusakuInfo, date: "1846-09-19", result: "B+R" }, moves: 197, added: "2026-12-27", collection: "Shusaku", thumb: thumb(data.shusaku128.moves, 19, 60), analysed: false, unfinished: false },
  { id: "nine", shelf: "downloaded", info: info({ black: "Izumo Tetsuya", white: "Yamada Shiho", blackRank: "3p", whiteRank: "1p", size: 9, komi: 5.5, date: "1988-01-09", event: "Mini-Go", result: "W+T" }), moves: 50, added: "2026-12-26", collection: "9×9 professional games", thumb: thumb(data.nine.moves, 9, 50), analysed: false, unfinished: false },
];
function listGames(q: LibraryQuery): LibraryPage {
  const text = q.text.trim().toLowerCase();
  const all = shelf.filter((g) => (!q.shelf || g.shelf === q.shelf) && (!q.collection || g.collection === q.collection) && (!q.size || g.info.size === q.size) && (!text || [g.info.black, g.info.white, g.info.event, g.info.date].join(" ").toLowerCase().includes(text)));
  const names = [...new Set(shelf.flatMap((g) => g.collection ?? []))];
  return { total: all.length, games: all.slice(q.offset, q.offset + q.limit), collections: names.map((name) => ({ name, count: shelf.filter((g) => g.collection === name).length })) };
}
function openGame(id: string): Game {
  if (id === "play") return playGame(99);
  if (id === "shusaku") return shusakuGame();
  if (id === "two") return twoGame();
  const found = shelf.find((g) => g.id === id);
  if (!found) throw "That game is no longer in the library.";
  const moves = id === "shusaku128" ? data.shusaku128.moves : id === "bot9" ? data.bot9.moves : data.nine.moves;
  const g = make(id, found.shelf === "local" ? "play" : "record", found.info, moves, []);
  g.ended = true;
  if (g.kind === "record") g.at = 0;
  return g;
}
// A few from crates/library/src/packs.rs.
const packs: Pack[] = [
  ["shusaku", "Honinbo Shusaku", "Japan's most admired player of the 19th century, 1839 to 1862", 231_723, 470, true],
  ["go_seigen", "Go Seigen", "The strongest player of the 20th century to many, 1926 to 1989", 433_768, 891, false],
  ["alphago", "AlphaGo", "Against Lee Sedol, Ke Jie and itself, 2015 to 2017", 392_186, 221, false],
  ["dosaku", "Honinbo Dosaku", "The 17th century, when modern opening play began", 65_377, 156, false],
  ["9x9", "9×9 professional games", "Short games, good for tactics", 80_715, 517, false],
  ["honinbo", "Honinbo title", "The oldest title in Japan, 1939 to 2026", 3_022_008, 6404, false],
  ["all", "Whole database", "Everything above and much more, 17th century to today", 48_423_003, 95_000, false],
].map(([id, name, text, bytes, games, installed]) => ({
  id, name, text, bytes, games, installed, source: "Andries Brouwer's Go database, CWI Amsterdam (homepages.cwi.nl/~aeb/go/games)",
  terms: "The collector claims no rights to these games. That is his statement, not a licence.",
}) as Pack);
const ogs: OgsGame[] = Array.from({ length: 24 }, (_, i) => ({ id: 70000 + i, black: i % 2 ? "stone_reader" : `player ${i + 3}`, white: i % 2 ? `player ${i + 3}` : "stone_reader", blackRank: "11k", whiteRank: "12k", date: `2026-12-${String(24 - i).padStart(2, "0")}`, size: i % 5 === 2 ? 9 : 19, handicap: i % 4 === 3 ? 3 : 0, result: ["W+R", "B+5.5", "B+R", "W+T", "B+12.5"][i % 5], inLibrary: i === 1 }));

const running = new Map<string, boolean>();
async function download(id: string, total: number, done: () => void) {
  running.set(id, true);
  const send = (p: Partial<DownloadProgress>) => emit("download://progress", { id, done: 0, total, state: "running", error: null, ...p });
  for (let i = 0; i <= 20; i++) {
    if (!running.get(id)) return send({ state: "cancelled" });
    send({ done: Math.round((total * i) / 20) });
    await wait(150);
  }
  done();
  send({ done: total, state: "done" });
}

/** The look back at a game of two people, at one side or at both. */
function reviewTwo(g: Game, side: Color | null): Review {
  const line = path(g).map((i) => g.nodes[i]);
  const mine = line.filter((n) => !side || n.color === side);
  const bad = mine.filter((n) => n.verdict === "mistake" || n.verdict === "blunder").sort((a, b) => (b.loss ?? 0) - (a.loss ?? 0));
  const cost = Math.round(bad.reduce((sum, n) => sum + (n.loss ?? 0), 0));
  const whose = side && `${side === "black" ? "Black" : "White"}'s`;
  const lost = (from: number, to: number) => bad.filter((n) => n.depth >= from && n.depth <= to).reduce((sum, n) => sum + (n.loss ?? 0), 0);
  const note = (n: Node): Note => {
    const said = g.thread.find((t) => t.kind === "note" && t.moveNumber === n.depth && t.note.verdict !== null);
    return said?.kind === "note" ? said.note : { moveNumber: n.depth, verdict: n.verdict, title: `${n.color === "black" ? "Black" : "White"} played ${n.point}`, text: `[[${n.point}]] touches no other stone. The largest open area was on the other side of the board.`, sources: [{ kind: "engine", label: `KataGo · ${Math.round(n.loss ?? 0)} points` }] };
  };
  return {
    headline: bad.length === 0 ? (whose ? `No mistakes found in ${whose} moves.` : "No large mistakes found.") : whose ? `${bad.length === 1 ? "One" : "Two"} of ${whose} moves cost ${cost} points${bad.length === 1 ? "" : ", all in the middle game"}.` : `Three moves cost ${cost} points, all in the middle game.`,
    analysed: mine.length, total: mine.length, practise: bad.length > 1 ? { title: "Urgent before big", text: "The point that was needed was also the other side's best next move. Ask first where both sides want to play." } : null,
    phases: line.length < 48 ? [{ phase: "opening", from: 1, to: line.length, lost: lost(1, line.length) }] : [{ phase: "opening", from: 1, to: 47, lost: lost(1, 47) }, { phase: "middle", from: 48, to: line.length, lost: lost(48, line.length) }],
    moves: bad.map((n) => ({ moveNumber: n.depth, board: n.board, note: note(n) })),
  };
}

const commands: Record<string, (a: never) => unknown> = {
  game_current: () => game && view(game),
  game_prepare: () => null,
  game_new: ({ options: o }: { options: NewGame }) => {
    if (o.names) {
      const name = (typed: string, color: string) => typed.replace(/\s+/g, " ").trim().slice(0, 30) || color;
      game = make(uid(), "play", info({ black: name(o.names.black, "Black"), white: name(o.names.white, "White"), blackRank: "", whiteRank: "", size: o.size, komi: o.komi, handicap: o.handicap, rules: o.rules }), [], []);
      Object.assign(game, { you: null, twoPeople: true, opponent: null, saved: false });
      settings = { ...settings, coach: o.coach };
      return view(game);
    }
    if (engine.state === "missing") throw "There is no opponent yet: the engine is not installed. Install it in Settings, under Engine.";
    const you = o.you === "random" ? (Math.random() < 0.5 ? "black" : "white") : o.you;
    const rank = o.opponentRank;
    game = make(uid(), "play", info({ [you === "black" ? "whiteRank" : "blackRank"]: rank, black: you === "black" ? "You" : "Sidestone", white: you === "black" ? "Sidestone" : "You", ...(you === "white" ? { whiteRank: "12k" } : {}), size: o.size, komi: o.komi, handicap: o.handicap, rules: o.rules }), [], []);
    Object.assign(game, { you, saved: false, opponent: rank === "max" ? "full strength" : `plays like ${rank.replace("k", " kyu").replace("d", " dan")}` });
    settings = { ...settings, coach: o.coach };
    if (toPlay(game) !== you) void reply(game);
    return view(game);
  },
  game_open: ({ id }: { id: string }) => view((game = openGame(id))),
  game_play: ({ point, last }: { point: string; last?: number }) => {
    const g = need();
    if (g.twoPeople && !g.ended && last !== undefined && last !== Math.max(...g.main)) throw "The game has gone on since then, so this move was not played.";
    if (g.kind === "play" && !g.ended && !g.twoPeople && toPlay(g) !== g.you) throw "Wait for the other player's move.";
    const n = append(g, g.at, toPlay(g), point);
    if (n === null) throw point === g.nodes[g.at].ko ? "Ko: play somewhere else first, then you may take back." : "That point is not free to play.";
    const passed = point === "pass" && g.nodes[g.at].point === "pass" && g.at > 0;
    g.at = n;
    if (g.kind === "play" && !g.ended) {
      g.main.add(n);
      if (passed) Object.assign(g, { ended: true, result: "W+1.5" });
      else {
        if (g.id === "play" && point === "S14") g.thread.push({ id: uid(), kind: "note", moveNumber: g.nodes[n].depth, note: S14, canTakeBack: true });
        if (!g.twoPeople) void reply(g);
        else if (point === "pass") {
          const [who, them] = g.nodes[n].color === "black" ? ["Black", "White"] : ["White", "Black"];
          g.thread.push({ id: uid(), kind: "note", moveNumber: g.nodes[n].depth, canTakeBack: false, note: { moveNumber: g.nodes[n].depth, verdict: null, title: `${who} passed`, text: `If ${them} passes too, the game ends and is counted. If not, ${them} plays on.`, sources: [] } });
        }
      }
    }
    return view(g);
  },
  game_undo: ({ node, last }: { node?: number; last?: number } = {}) => {
    const g = need();
    if (g.twoPeople) g.at = Math.max(...g.main);
    if (node !== undefined && (last !== g.at || (node !== last && g.nodes[g.at].parent !== node))) throw "The game has gone on since then, so nothing was taken back.";
    const steps = g.twoPeople ? (node === undefined || node === last ? 1 : 2) : toPlay(g) === g.you ? 2 : 1;
    for (let i = 0; i < steps && g.at > 0; i++) {
      const gone = g.at;
      g.at = g.nodes[gone].parent;
      g.nodes[g.at].next = g.nodes[g.at].next.filter((n) => n !== gone);
      g.main.delete(gone);
    }
    g.thread = g.thread.filter((t) => t.moveNumber <= g.nodes[g.at].depth);
    thinking = false;
    return view(g);
  },
  game_resign: () => view(Object.assign(need(), { ended: true, result: (need().you ?? toPlay(need())) === "black" ? "W+R" : "B+R" })),
  game_goto: ({ node }: { node: number }) => view(Object.assign(need(), { at: node })),
  game_step: ({ by }: { by: number }) => {
    const g = need();
    const line = [0, ...path(g)];
    g.at = line[Math.max(0, Math.min(line.length - 1, g.nodes[g.at].depth + by))];
    return view(g);
  },
  game_main_line: () => {
    const g = need();
    while (!g.main.has(g.at)) g.at = g.nodes[g.at].parent;
    return view(g);
  },
  game_hint: async ({ step }: { step: HintStep }) => (await wait(250), hints[step](need())),
  game_show_better: async ({ moveNumber }: { moveNumber: number }) => {
    const g = need();
    await wait(250);
    if (moveNumber === 99 && g.id === "play") return { step: "move", area: null, point: "R16", pv: ["R16", "N5", "E17", "B11"], sources: [{ kind: "engine", label: "KataGo · B+13.0" }], text: "Playing [[R16]] yourself joins both groups in one move. Now White gets to play there first." } satisfies Hint;
    return hints.move({ ...g, at: path(g)[moveNumber - 2] ?? 0 });
  },
  game_save: () => (Object.assign(need(), { saved: true }), changed(), need().id),
  game_review: ({ side }: { side: Color | null }): Review => (need().twoPeople ? reviewTwo(need(), side) : {
    headline: "White won by 1.5", analysed: 230, total: 230, practise: { title: "Urgent before big", text: "A larger point was open both times." },
    phases: [{ phase: "opening", from: 1, to: 47, lost: 3 }, { phase: "middle", from: 48, to: 213, lost: 15 }, { phase: "endgame", from: 214, to: 230, lost: 2 }],
    moves: [
      { moveNumber: 99, board: thumb(data.play.moves, 19, 99), note: { ...S14, title: "S14", text: "You made a safe group safer and left the cut at [[R16]]. Before adding to a group, check whether it can be cut off." } },
      { moveNumber: 123, board: thumb(data.play.moves, 19, 123), note: { moveNumber: 123, verdict: "mistake", title: "A6", text: "The capture at [[A6]] is worth a few points at the edge, while White was free to come out in the centre.", sources: [{ kind: "engine", label: "KataGo · 6 points" }] } },
    ],
  }),
  game_sgf: () => "(;GM[1]FF[4])",
  game_export: ({ path }: { path: string }) => path,
  chat_ask: ({ text }: { text: string }) => {
    const g = need();
    const id = uid();
    const moveNumber = g.nodes[g.at].depth;
    const answer = ANSWERS.find((a) => a.about.test(text))!;
    const entry: ThreadEntry = { id, kind: "answer", moveNumber, text: "", sources: [], model: "Claude · your plan", status: "streaming", error: null, dropped: 0 };
    g.thread.push({ id: uid(), kind: "question", moveNumber, text }, entry);
    const job = (answering = { id, stop: false });
    void (async () => {
      const words = answer.text.split(/(?= )/);
      await wait(500);
      for (let i = 1; i <= words.length && !job.stop; i++) {
        entry.text = words.slice(0, i).join("");
        emit("chat://delta", { id, text: entry.text });
        await wait(35);
      }
      Object.assign(entry, job.stop ? { status: "stopped" } : { status: "done", sources: answer.sources, dropped: answer.dropped });
      changed();
    })();
    setTimeout(changed);
    return id;
  },
  chat_stop: () => { if (answering) answering.stop = true; },
  library_list: ({ query }: { query: LibraryQuery }) => listGames(query),
  library_import: ({ paths }: { paths: string[] }) => {
    const ids = paths.map(uid);
    for (const [i, p] of paths.entries()) shelf.unshift({ ...shelf.find((g) => g.id === "bot9")!, id: ids[i], added: "2026-12-28", collection: null, info: info({ black: p.split("/").pop()!, size: 9 }) });
    emit("library://changed", null);
    return { added: paths.length, skipped: [], ids };
  },
  library_delete: ({ ids }: { ids: string[] }) => { shelf = shelf.filter((g) => !ids.includes(g.id)); emit("library://changed", null); },
  packs_list: () => packs,
  pack_download: ({ id }: { id: string }) => {
    const p = packs.find((x) => x.id === id)!;
    void download(id, p.bytes, () => { p.installed = true; emit("library://changed", null); });
  },
  pack_remove: ({ id }: { id: string }) => { packs.find((x) => x.id === id)!.installed = false; emit("library://changed", null); },
  ogs_players: async ({ query }: { query: string }) => (await wait(400), [{ id: 1, name: query, rank: "12k", professional: false }, { id: 2, name: `${query}_2`, rank: "3d", professional: false }]),
  ogs_games: async ({ page }: { page: number }) => (await wait(400), { games: ogs.slice((page - 1) * 10, page * 10), more: page * 10 < ogs.length }),
  ogs_import: async () => {
    await wait(500);
    const id = uid();
    shelf.unshift({ ...shelf.find((g) => g.id === "nine")!, id, shelf: "downloaded", collection: "Online Go Server" });
    emit("library://changed", null);
    return id;
  },
  game_resume: () => null,
  update_status: () => update,
  update_look: async () => (await wait(600), Object.assign(update, { lookedAt: Math.floor(Date.now() / 1000) })),
  update_download: async () => {
    let there = false;
    await download("update", update.found!.file!.bytes, () => { there = true; update.found!.ready = true; emit("update://changed", update); });
    if (!there) throw "Cancelled";
  },
  update_install: async () => { await wait(1200); throw "The example data can't install anything."; },
  settings_get: () => settings,
  settings_set: ({ settings: s }: { settings: Settings }) => {
    engine.judging = { light: s.engine.judging !== "thorough" && s.engine.checkedVisits >= 10, seconds: 4.1 };
    emit("engine://status", engine);
    return (settings = structuredClone(s));
  },
  engine_status: () => engine,
  engine_install: ({ id }: { id: string }) => {
    const a = engine.assets.find((x) => x.id === id)!;
    void download(id, a.bytes, () => {
      a.installed = true;
      if (id === "network-strong") engine.checkedAvailable = true;
      if (engine.assets.filter((x) => ["engine-cpu-avx2", "network-quick", "network-strong"].includes(x.id)).every((x) => x.installed)) engine.state = "ready";
      emit("engine://status", engine);
    });
  },
  asset_remove: ({ id }: { id: string }) => { engine.assets.find((x) => x.id === id)!.installed = false; emit("engine://status", engine); },
  download_cancel: ({ id }: { id: string }) => { running.set(id, false); },
  engine_restart: async () => { engine.state = "starting"; emit("engine://status", engine); await wait(900); engine.state = "ready"; emit("engine://status", engine); },
  ai_providers: () => providers,
  ai_set_key: ({ provider }: { provider: string }) => { Object.assign(providers.find((p) => p.id === provider)!, { state: "ready", detail: "Key saved", models: [{ id: "default", name: "Default" }] }); },
  ai_clear_key: ({ provider }: { provider: string }) => { Object.assign(providers.find((p) => p.id === provider)!, { state: "noKey", detail: null, models: [] }); },
};

export const backend: Backend = {
  async call(command, args) {
    const run = commands[command];
    if (!run) throw `The mock does not know "${command}".`;
    await wait(20);
    return structuredClone(await run((args ?? {}) as never));
  },
  on(event, handler) {
    const set = handlers.get(event) ?? new Set();
    handlers.set(event, set.add(handler));
    return () => set.delete(handler);
  },
};
