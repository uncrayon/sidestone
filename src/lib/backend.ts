// The only door to the Rust side. One function per command in docs/ARCHITECTURE.md.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  AiProvider, Color, DownloadProgress, EngineStatus, GameView, Hint, HintStep, LibraryPage, LibraryQuery,
  NewGame, OgsGame, OgsPlayer, Pack, Review, Settings, UpdateStatus,
} from "./types";

export interface Events {
  "game://changed": GameView;
  /** The whole answer so far, not the new part. */
  "chat://delta": { id: string; text: string };
  "download://progress": DownloadProgress;
  "engine://status": EngineStatus;
  "library://changed": null;
  /** Why the open game is not on the disk. Sent once, until a save goes well again. */
  "save://failed": string;
  "update://changed": UpdateStatus;
}
export interface ImportResult { added: number; skipped: { file: string; why: string }[]; /** Library ids of the games found, those that were there already included. */ ids: string[] }

export interface Backend {
  call(command: string, args?: Record<string, unknown>): Promise<unknown>;
  on(event: string, handler: (payload: never) => void): () => void;
}

export const inTauri = "__TAURI_INTERNALS__" in window;

// The condition is a build-time constant, so the mock never reaches the production bundle.
let mock: Promise<Backend> | null = null;
function mockBackend(): Promise<Backend> | null {
  if (import.meta.env.DEV && !inTauri) return (mock ??= import("./mock").then((m) => m.backend));
  return null;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const fake = mockBackend();
  try {
    return (await (fake ? (await fake).call(command, args) : invoke(command, args))) as T;
  } catch (e) {
    throw new Error(errorText(e));
  }
}

/** Commands reject with a string a person can read. */
export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : "Something went wrong. Try again.";
}

/** Listens until the returned function is called. Safe to call from an effect's cleanup at once. */
export function on<K extends keyof Events>(event: K, handler: (payload: Events[K]) => void): () => void {
  let off: (() => void) | null = null;
  let stopped = false;
  const fake = mockBackend();
  const ready = fake ? fake.then((m) => m.on(event, handler)) : listen<Events[K]>(event, (e) => handler(e.payload));
  ready.then((stop) => (stopped ? stop() : (off = stop)), () => {});
  return () => {
    stopped = true;
    off?.();
    off = null;
  };
}

export const api = {
  gameCurrent: () => call<GameView | null>("game_current"),
  /** The game that was open when the app restarted for an update. */
  gameResume: () => call<GameView | null>("game_resume"),
  /** Gets the opponent ready while the person still chooses. Null when two people will play: then it makes room at once. */
  gamePrepare: (size: number | null) => call<void>("game_prepare", { size }),
  gameNew: (options: NewGame) => call<GameView>("game_new", { options }),
  gameOpen: (id: string) => call<GameView>("game_open", { id }),
  /** `last` is the newest move the person saw. With two people nothing is played when the game has gone on since. */
  gamePlay: (point: string, last?: number) => call<GameView>("game_play", { point, last }),
  /** With two people: the move to take back, and the last one the person saw. Nothing happens when the game has gone on since. */
  gameUndo: (node?: number, last?: number) => call<GameView>("game_undo", { node, last }),
  gameResign: () => call<GameView>("game_resign"),
  gameGoto: (node: number) => call<GameView>("game_goto", { node }),
  gameStep: (by: number) => call<GameView>("game_step", { by }),
  gameMainLine: () => call<GameView>("game_main_line"),
  gameHint: (step: HintStep) => call<Hint>("game_hint", { step }),
  gameShowBetter: (moveNumber: number) => call<Hint>("game_show_better", { moveNumber }),
  gameSave: () => call<string>("game_save"),
  /** `side` counts where the person plays neither side. Null for both. */
  gameReview: (side: Color | null) => call<Review>("game_review", { side }),
  gameSgf: () => call<string>("game_sgf"),
  gameExport: (path: string) => call<string>("game_export", { path }),
  chatAsk: (text: string) => call<string>("chat_ask", { text }),
  chatStop: () => call<void>("chat_stop"),
  libraryList: (query: LibraryQuery) => call<LibraryPage>("library_list", { query }),
  libraryImport: (paths: string[]) => call<ImportResult>("library_import", { paths }),
  libraryDelete: (ids: string[]) => call<void>("library_delete", { ids }),
  packsList: () => call<Pack[]>("packs_list"),
  packDownload: (id: string) => call<void>("pack_download", { id }),
  packRemove: (id: string) => call<void>("pack_remove", { id }),
  ogsPlayers: (query: string) => call<OgsPlayer[]>("ogs_players", { query }),
  ogsGames: (player: number, page: number) => call<{ games: OgsGame[]; more: boolean }>("ogs_games", { player, page }),
  ogsImport: (ref: string) => call<string>("ogs_import", { ref }),
  settingsGet: () => call<Settings>("settings_get"),
  settingsSet: (settings: Settings) => call<Settings>("settings_set", { settings }),
  engineStatus: () => call<EngineStatus>("engine_status"),
  engineInstall: (id: string) => call<void>("engine_install", { id }),
  assetRemove: (id: string) => call<void>("asset_remove", { id }),
  downloadCancel: (id: string) => call<void>("download_cancel", { id }),
  engineRestart: () => call<void>("engine_restart"),
  aiProviders: () => call<AiProvider[]>("ai_providers"),
  aiSetKey: (provider: string, key: string) => call<void>("ai_set_key", { provider, key }),
  aiClearKey: (provider: string) => call<void>("ai_clear_key", { provider }),
  updateStatus: () => call<UpdateStatus>("update_status"),
  updateLook: () => call<UpdateStatus>("update_look"),
  updateDownload: () => call<void>("update_download"),
  /** Restarts the app. It only comes back when that failed. */
  updateInstall: () => call<void>("update_install"),
};

/** File windows. In a plain browser there are none: opening returns nothing, saving uses the given name. */
export async function pickGameFiles(): Promise<string[]> {
  if (!inTauri) return ["/home/me/games/club-night.sgf"].filter(() => import.meta.env.DEV);
  const picked = await open({ multiple: true, title: "Import games", filters: [{ name: "Go games", extensions: ["sgf"] }] });
  return picked === null ? [] : Array.isArray(picked) ? picked : [picked];
}
export async function pickFolder(): Promise<string | null> {
  if (!inTauri) return null;
  const picked = await open({ directory: true, title: "Import a folder of games" });
  return typeof picked === "string" ? picked : null;
}
export async function pickFile(title: string): Promise<string | null> {
  if (!inTauri) return null;
  const picked = await open({ title });
  return typeof picked === "string" ? picked : null;
}
export async function pickSavePath(name: string): Promise<string | null> {
  if (!inTauri) return name;
  return save({ title: "Export game", defaultPath: name, filters: [{ name: "Go game", extensions: ["sgf"] }] });
}
