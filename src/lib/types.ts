// Mirrors crates/core/src/types.rs and src-tauri/src/session.rs. Points are GTP text; scores are Black's.
export type Color = "black" | "white";
export type Rules = "japanese" | "korean" | "chinese" | "aga" | "newZealand" | "trompTaylor";
/** "first" is a short look by the strong network: enough to clear a move, never to blame it. */
export type Depth = "quick" | "first" | "checked";
/** How moves are checked. "automatic" picks one of the others by the time a check takes here. */
export type Judging = "automatic" | "thorough" | "light";
export type Phase = "opening" | "middle" | "endgame" | "finished";
export type Verdict = "best" | "good" | "slack" | "mistake" | "blunder";
export type SourceKind = "engine" | "board" | "model";
export interface Source { kind: SourceKind; label: string }
export interface Candidate { point: string; visits: number; winrate: number; score: number; loss: number; pv: string[] }
export interface Analysis { depth: Depth; network: string; visits: number; winrate: number; score: number; scoreStdev: number; candidates: Candidate[]; ownership: number[]; ownershipStdev: number[] }
export interface Area { label: string; name: string; center: string; radius: number; text: string; value: number }
export interface GroupFact { color: Color; stones: string[]; liberties: string[]; status: "atari" | "weak" | "settled" | "dead"; text: string }
export interface PositionFacts { moveNumber: number; toPlay: Color; phase: Phase; phaseText: string; depth: Depth | null; score: number | null; winrate: number | null; blackPoints: number | null; whitePoints: number | null; opportunities: Area[]; groups: GroupFact[] }
export interface Note { moveNumber: number; verdict: Verdict | null; title: string; text: string; sources: Source[] }
export interface GameInfo { black: string; white: string; blackRank: string; whiteRank: string; date: string; event: string; place: string; result: string; rules: Rules; komi: number; size: number; handicap: number; assumed: string[]; extra: Record<string, string> }

// --- the open game ---
export type GameKind = "play" | "record";
export interface MoveItem { node: number; number: number; color: Color; point: string; verdict: Verdict | null; loss: number | null; scoreAfter: number | null; key: boolean; /** It may be a mistake, and a longer look has still to tell. */ checking?: boolean; /** Its verdict rests on a short look at both sides. */ short?: boolean }
export type ThreadEntry =
  | { id: string; kind: "note"; moveNumber: number; note: Note; canTakeBack: boolean }
  | { id: string; kind: "question"; moveNumber: number; text: string }
  | { id: string; kind: "answer"; moveNumber: number; text: string; sources: Source[]; model: string; status: "streaming" | "done" | "stopped" | "failed"; error: string | null; dropped: number; /** Not in English, so only its points and numbers were checked. */ unread?: boolean };
export interface GameView {
  id: string; kind: GameKind; saved: boolean; info: GameInfo;
  /** Which side the person plays; null when watching a record, and when two people play. */
  you: Color | null; opponent: string | null;
  /** Two people play each other at this computer. */
  twoPeople?: boolean;
  node: number; moveNumber: number; lineLength: number;
  /** Row by row from the top left: ".", "X" (Black), "O" (White). */
  board: string; toPlay: Color; lastMove: string | null; koPoint: string | null;
  captures: { black: number; white: number };
  line: MoveItem[];
  /** True when the current node is off the record's main line. */
  variation: boolean;
  analysis: Analysis | null; facts: PositionFacts | null;
  thinking: boolean; ended: boolean; result: string | null;
  thread: ThreadEntry[];
  /** Counts up with every change, so that a slow reply cannot overwrite a newer event. */
  revision?: number;
  /** Why the opponent does not move, when it can't. */
  problem?: string | null;
  /** The file of this game was deleted from the library while the game was open. */
  removed?: boolean;
}
export interface NewGame { size: 9 | 13 | 19; you: Color | "random"; opponentRank: string /* "10k", "1d", "max" */; handicap: number; komi: number; rules: Rules; coach: CoachMode; /** Set when two people play each other here. Then `you` and the rank count for nothing. */ names?: { black: string; white: string } }
export type CoachMode = "quiet" | "mistakes" | "guided";
export type HintStep = "area" | "idea" | "move";
export interface Hint { step: HintStep; text: string; area: Area | null; point: string | null; pv: string[]; sources: Source[] }
export interface Review { headline: string; moves: { moveNumber: number; note: Note; board: string }[]; phases: { phase: Phase; from: number; to: number; lost: number }[]; practise: { title: string; text: string } | null; analysed: number; total: number }

// --- library ---
export type Shelf = "local" | "downloaded";
export interface LibraryGame { id: string; shelf: Shelf; info: GameInfo; moves: number; added: string; collection: string | null; /** Position after 60 moves or the last. */ thumb: string; analysed: boolean; /** Played here, and not over: it can still go on. */ unfinished: boolean }
export interface LibraryQuery { shelf: Shelf | null; text: string; collection: string | null; size: number | null; offset: number; limit: number }
export interface LibraryPage { total: number; games: LibraryGame[]; collections: { name: string; count: number }[] }
export interface Pack { id: string; name: string; text: string; bytes: number; games: number | null; installed: boolean; source: string; terms: string }
export interface OgsPlayer { id: number; name: string; rank: string; professional: boolean }
export interface OgsGame { id: number; black: string; white: string; blackRank: string; whiteRank: string; date: string; size: number; handicap: number; result: string; inLibrary: boolean }

// --- settings ---
export interface Layers { territory: boolean; opportunities: boolean; danger: boolean; bestMoves: boolean; mistakes: boolean; moveNumbers: boolean; coordinates: boolean }
export interface Settings {
  theme: "system" | "dark" | "light"; coach: CoachMode;
  /** Points a move must lose before the coach stops you. */
  mistakePoints: number; blunderPoints: number;
  offerTakeBack: boolean; layers: Layers; layersWhilePlaying: "hint" | "always";
  phaseNotices: boolean; pauseWhileTyping: boolean; replaySeconds: number; stopAtKeyMoves: boolean;
  level: string /* your rank, "12k": sets how much the coach explains */;
  /** Ask github.com once a day whether there is a newer version. */
  lookForUpdates: boolean;
  engine: { path: string | null; config: string | null; quickNetwork: string | null; strongNetwork: string | null; humanNetwork: string | null; checkedVisits: number; judging: Judging; threads: number };
  ai: { provider: string; model: string | null; explainNotes: boolean; /** Address of a local or other OpenAI-compatible server. Null looks for one on this computer. */ localUrl?: string | null };
}
export interface EngineAsset { id: string; kind: "engine" | "network"; role: "engine" | "quick" | "strong" | "human"; name: string; text: string; bytes: number; installed: boolean; available: boolean; reason: string | null; /** Part of the set that suits this computer. */ recommended?: boolean; /** It came inside the app: nothing to download, nothing to remove. */ included?: boolean; /** Who made it and under which licence. */ terms?: string }
export interface EngineStatus { state: "missing" | "starting" | "tuning" | "ready" | "failed"; version: string | null; backend: string | null; message: string | null; assets: EngineAsset[]; /** A strong and a human-like network can be used, installed here or named in the settings. */ checkedAvailable?: boolean; humanAvailable?: boolean; /** The way that is in use for the open game, and the seconds a check takes. Null before some were timed. */ judging?: { light: boolean; seconds: number | null } }
export interface AiProvider { id: string; name: string; kind: "plan" | "key"; state: "ready" | "missing" | "tooOld" | "signedOut" | "noKey"; detail: string | null; models: { id: string; name: string }[]; /** Where to create a key. */ keyUrl?: string | null; /** The end of the saved key, to tell which one it is. */ keyHint?: string | null }
export interface UpdateFound { version: string; /** Text from the network: show it as plain text only. */ notes: string; page: string; /** The package for this computer, when the app came from one. */ file: { name: string; url: string; bytes: number } | null; /** Sidestone can put it in place by itself. */ byItself: boolean; /** On the disk, and only waits for a restart. */ ready: boolean }
export interface UpdateStatus { /** Seconds since 1970. */ lookedAt: number | null; found: UpdateFound | null }
export interface DownloadProgress { id: string; done: number; total: number | null; state: "running" | "done" | "failed" | "cancelled"; error: string | null }
