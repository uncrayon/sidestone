// What the window shows. The game itself lives on the Rust side; this keeps the last snapshot and
// the few things only the interface knows: which screen, which preview, whether a replay runs.
import { useSyncExternalStore } from "react";
import { api, errorText, on } from "./backend";
import { isLive } from "./board";
import { putOffFor, readPutOff, type PutOff } from "./update";
import { sawVersion, VERSION } from "./whatsNew";
import type { AiProvider, Color, EngineStatus, GameView, Hint, HintStep, NewGame, Settings, UpdateStatus } from "./types";

export type Screen =
  | { name: "game" } | { name: "library" } | { name: "find" } | { name: "review" } | { name: "firstRun" }
  | { name: "settings"; section?: string };

export interface AppState {
  screen: Screen;
  game: GameView | null;
  settings: Settings | null;
  engine: EngineStatus | null;
  providers: AiProvider[];
  /** The hint for the position on the board. Gone as soon as the position changes. */
  hint: Hint | null;
  hintBusy: boolean;
  /** Better moves the person asked to see, by move number. */
  better: Record<number, Hint>;
  /** Notes the person answered with "Play on". */
  settled: string[];
  /** A point named in the text, pointed at (hover) or kept on the board (pinned). */
  preview: { point: string; moveNumber: number; pinned: boolean } | null;
  /** The T key: shows or hides territory whatever the layers say. Null follows the layers. */
  territory: boolean | null;
  playing: boolean;
  /** The replay waits for the engine to look at the move on the board. */
  checking: boolean;
  /** The move from the review that the person wants to play better. */
  trying: { number: number; point: string; loss: number | null } | null;
  /** The coach's pane is open. A hint opens it, because that is where its text is. */
  coachOpen: boolean;
  /** The text of answers that are still being written, by entry id. */
  deltas: Record<string, string>;
  /** Whose moves the review is about, where the person plays neither side. Null for both. */
  reviewSide: Color | null;
  /** "update" says what a newer version brings, "whatsNew" what this one brought. */
  dialog: "newGame" | "resign" | "update" | "whatsNew" | null;
  update: UpdateStatus | null;
  /** What the person said about a version: not now, or never. */
  putOff: PutOff | null;
  toast: string | null;
  /** The message is about the version that was just installed. */
  toastNews: boolean;
}

let state: AppState = {
  screen: { name: "game" }, game: null, settings: null, engine: null, providers: [], hint: null, hintBusy: false, better: {}, settled: [],
  preview: null, territory: null, playing: false, checking: false, trying: null, coachOpen: true, deltas: {}, reviewSide: null, dialog: null, update: null, putOff: null, toast: null, toastNews: false,
};
const listeners = new Set<() => void>();

export const get = () => state;
export function set(patch: Partial<AppState>) {
  state = { ...state, ...patch };
  listeners.forEach((l) => l());
}
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
/** `pick` must return something that keeps its identity while nothing changed: a field, not a new object. */
export function useStore<T>(pick: (s: AppState) => T): T {
  return useSyncExternalStore(subscribe, () => pick(state));
}

export function showCoach(open: boolean) {
  localStorage.setItem("sidestone.coach", open ? "open" : "closed");
  set({ coachOpen: open });
}

let toastTimer = 0;
export function toast(text: string | null, news = false) {
  clearTimeout(toastTimer);
  set({ toast: text, toastNews: news });
  if (text) toastTimer = window.setTimeout(() => set({ toast: null }), news ? 20_000 : 7000);
}
/** Runs a command and tells the person when it fails. */
async function attempt<T>(work: () => Promise<T>): Promise<T | undefined> {
  try {
    return await work();
  } catch (e) {
    toast(errorText(e));
  }
}

export function receive(game: GameView | null) {
  const old = state.game;
  if (!game || !old || game.id !== old.id) {
    set({ game, hint: null, better: {}, settled: [], preview: null, territory: null, playing: false, trying: null, deltas: {}, reviewSide: null });
    return;
  }
  if ((game.revision ?? 0) < (old.revision ?? 0)) return;
  if (game.node === old.node) return set({ game });
  // A move that was taken back takes its better move with it.
  const better = Object.fromEntries(Object.entries(state.better).filter(([n]) => Number(n) <= game.lineLength));
  // Somewhere else in the game, the task is over.
  const { trying } = state;
  const still = trying && (game.moveNumber === trying.number - 1 || (game.variation && game.moveNumber >= trying.number));
  set({ game, hint: null, preview: null, better, trying: still ? trying : null });
}
const change = (work: () => Promise<GameView>) => attempt(async () => receive(await work()));

/** Loads everything the window needs and listens for changes. Returns the clean-up. */
export function start(): () => void {
  set({ coachOpen: localStorage.getItem("sidestone.coach") !== "closed", putOff: readPutOff() });
  const offs = [
    on("game://changed", receive),
    on("chat://delta", ({ id, text }) => set({ deltas: { ...state.deltas, [id]: text } })),
    on("engine://status", (engine) => set({ engine })),
    on("save://failed", (why) => toast(why)),
    on("update://changed", (update) => set({ update })),
  ];
  void attempt(async () => {
    const [settings, open, engine, update] = await Promise.all([api.settingsGet(), api.gameCurrent(), api.engineStatus(), api.updateStatus()]);
    set({ settings, engine, update });
    const game = open ?? (await api.gameResume());
    if (!state.game) receive(game);
    if (sawVersion()) toast(`Sidestone is now ${VERSION}.${game && !open ? " Your game is where you left it." : ""}`, true);
    // With an engine inside the app only the strong network is missing, and the coach needs that one too.
    if (!game && (engine.state === "missing" || engine.checkedAvailable === false) && !localStorage.getItem("sidestone.welcomed")) set({ screen: { name: "firstRun" } });
  });
  void refreshProviders();
  // KataGo may have been installed in the meantime, in a terminal.
  const back = () => void (state.engine?.state === "missing" && refreshEngine());
  window.addEventListener("focus", back);
  return () => {
    offs.forEach((off) => off());
    window.removeEventListener("focus", back);
  };
}
export const refreshEngine = () => attempt(async () => set({ engine: await api.engineStatus() }));
export const refreshProviders = () => attempt(async () => set({ providers: await api.aiProviders() }));
/** Settings and models may have changed on another screen. */
export const refreshSettings = () => attempt(async () => set({ settings: await api.settingsGet() }));

export const go = (screen: Screen) => set({ screen, playing: false, dialog: null });

export async function saveSettings(patch: Partial<Settings>) {
  const old = state.settings;
  if (!old) return;
  const next = { ...old, ...patch };
  set({ settings: next });
  await attempt(async () => {
    try {
      const saved = await api.settingsSet(next);
      // A second switch flipped meanwhile must not flicker back.
      if (state.settings === next) set({ settings: saved });
    } catch (e) {
      if (state.settings === next) set({ settings: old });
      throw e;
    }
  });
}

// --- the game ---
export const newGame = (options: NewGame) =>
  attempt(async () => {
    receive(await api.gameNew(options));
    // Whoever plays is past the welcome screen. It would hide this game at the next start.
    localStorage.setItem("sidestone.welcomed", "yes");
    set({ screen: { name: "game" }, dialog: null });
    void refreshSettings();
  });
export const openGame = (id: string) =>
  attempt(async () => {
    receive(await api.gameOpen(id));
    go({ name: "game" });
  });
/** The newest move of a game of two people as the person sees it. */
const newest = (game: GameView | null) => (game?.twoPeople && isLive(game) ? game.line[game.line.length - 1]?.node ?? game.node : undefined);
export const play = (point: string) => change(() => api.gamePlay(point, newest(state.game)));

/** Of two people both press the same button, and the second pass ends the game for good. */
const PASS_AGAIN = 1000;
let passed = { game: "", at: 0 };
export async function pass() {
  const { game } = state;
  if (!game) return;
  const now = Date.now();
  // The second half of a double click is not the other player's pass.
  if (game.twoPeople && passed.game === game.id && now - passed.at < PASS_AGAIN) return;
  passed = { game: game.id, at: now };
  await play("pass");
}
/** Takes back the person's last move, or with two people the last one, or the move of this node and the one after it. */
export const undo = (node?: number) =>
  change(() => {
    const { game } = state;
    passed.at = 0;
    const last = game?.twoPeople ? game.line[game.line.length - 1]?.node : undefined;
    return last === undefined ? api.gameUndo() : api.gameUndo(node ?? last, last);
  });
export const resign = () => change(() => api.gameResign());
export const mainLine = () => change(() => api.gameMainLine());

/** A held-down arrow key sends steps faster than they come back: the ones in between are added up. */
let owed = 0;
let stepping = false;
export async function step(by: number) {
  owed += by;
  if (stepping) return;
  stepping = true;
  while (owed !== 0) {
    const now = owed;
    owed = 0;
    await change(() => api.gameStep(now));
  }
  stepping = false;
}
export const FAR = 100_000;
export async function gotoMove(n: number) {
  const { game } = state;
  if (!game || n === game.moveNumber) return;
  const item = game.line[n - 1];
  if (n <= 0 || !item) return step(-FAR);
  await change(() => api.gameGoto(item.node));
}
/** To a move of the game itself, also from a line that was only tried. The review counts these. */
export async function gotoInGame(n: number) {
  if (state.game?.variation) await mainLine();
  await gotoMove(n);
}
/** Back to before a move, to find a better one. */
export async function tryAgain(n: number) {
  await gotoInGame(n - 1);
  const move = state.game?.line[n - 1];
  if (move && state.game!.moveNumber === n - 1) set({ trying: { number: n, point: move.point, loss: move.loss } });
}

const NEXT: Record<HintStep, HintStep> = { area: "idea", idea: "move", move: "move" };
/** The next of the three hints for this position, or the one named. */
export async function hint(want?: HintStep) {
  const { game, hint: old, hintBusy } = state;
  if (!game || hintBusy) return;
  const step = want ?? (old ? NEXT[old.step] : "area");
  if (old?.step === step) return;
  set({ hintBusy: true });
  const next = await attempt(() => api.gameHint(step));
  // The answer belongs to the position it was asked for.
  const same = state.game?.id === game.id && state.game.node === game.node;
  set({ hintBusy: false, ...(next && same ? { hint: next } : {}) });
  if (next && same && !state.coachOpen) showCoach(true);
}
export async function toggleBetter(moveNumber: number) {
  const { [moveNumber]: shown, ...rest } = state.better;
  if (shown) return set({ better: rest });
  const { game } = state;
  const found = await attempt(() => api.gameShowBetter(moveNumber));
  if (found && state.game?.id === game?.id) set({ better: { ...state.better, [moveNumber]: found } });
}

/** The engine could not move. A fresh start is the one thing that may help, and the Rust side then asks again. */
export const retryOpponent = () => attempt(() => api.engineRestart());

export const saveGame = () => attempt(async () => {
  await api.gameSave();
  toast("Saved to your library.");
});

// --- questions ---
export async function ask(text: string): Promise<boolean> {
  set({ playing: false });
  return (await attempt(() => api.chatAsk(text))) !== undefined;
}
export const stopAnswer = () => attempt(() => api.chatStop());

// --- a newer version ---
export const refreshUpdate = async () => set({ update: await api.updateStatus() });
/** Keeps quiet about this version for a while, or for good. The menu and Settings still say it. */
export const putOff = (version: string, forGood: boolean) => set({ putOff: putOffFor(version, forGood), dialog: null });
