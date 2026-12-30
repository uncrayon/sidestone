// Pure helpers for drawing. The Rust side owns the rules of the game; the small rule helper
// here only works out what a preview or an earlier position looks like.
import type { Color, GameView, Hint, MoveItem, Settings } from "./types";

const LETTERS = "ABCDEFGHJKLMNOPQRSTUVWXYZ";
export type Stones = string;
export interface XY { x: number; y: number }

export const other = (c: Color): Color => (c === "black" ? "white" : "black");
export const stoneOf = (c: Color) => (c === "black" ? "X" : "O");
export const colorName = (c: Color) => (c === "black" ? "Black" : "White");

/** "S14" to column and row from the top left, or null for "pass" and anything off the board. */
export function toXY(point: string, size: number): XY | null {
  const m = /^([A-HJ-Z])([1-9]\d?)$/i.exec(point.trim());
  if (!m) return null;
  const x = LETTERS.indexOf(m[1].toUpperCase());
  const y = size - Number(m[2]);
  return x < 0 || x >= size || y < 0 || y >= size ? null : { x, y };
}
export const toPoint = (x: number, y: number, size: number) => `${LETTERS[x]}${size - y}`;
export const columns = (size: number) => LETTERS.slice(0, size).split("");
export const emptyBoard = (size: number): Stones => ".".repeat(size * size);

function neighbours(i: number, size: number): number[] {
  const x = i % size;
  const out: number[] = [];
  if (x > 0) out.push(i - 1);
  if (x < size - 1) out.push(i + 1);
  if (i >= size) out.push(i - size);
  if (i < size * (size - 1)) out.push(i + size);
  return out;
}

/** The connected stones at `start` and the empty points next to them. */
export function groupAt(board: ArrayLike<string>, start: number, size: number): { stones: number[]; liberties: number[] } {
  const stones = new Set([start]);
  const liberties = new Set<number>();
  const todo = [start];
  while (todo.length) {
    for (const n of neighbours(todo.pop()!, size)) {
      if (board[n] === ".") liberties.add(n);
      else if (board[n] === board[start] && !stones.has(n)) {
        stones.add(n);
        todo.push(n);
      }
    }
  }
  return { stones: [...stones], liberties: [...liberties] };
}

export interface Placed { board: Stones; captured: number[]; /** Where an immediate recapture would repeat the position. */ ko: string | null }

/** Places a stone and removes what it captures. Null when the point is taken or the move is suicide. */
export function place(board: Stones, size: number, color: Color, point: string): Placed | null {
  if (point === "pass") return { board, captured: [], ko: null };
  const at = toXY(point, size);
  if (!at) return null;
  const i = at.y * size + at.x;
  if (board[i] !== ".") return null;
  const cells = board.split("");
  cells[i] = stoneOf(color);
  const captured: number[] = [];
  for (const n of neighbours(i, size)) {
    if (cells[n] !== stoneOf(other(color))) continue;
    const group = groupAt(cells, n, size);
    if (group.liberties.length > 0) continue;
    for (const s of group.stones) {
      cells[s] = ".";
      captured.push(s);
    }
  }
  const own = groupAt(cells, i, size);
  if (own.liberties.length === 0) return null;
  const ko = captured.length === 1 && own.stones.length === 1 && own.liberties.length === 1;
  return { board: cells.join(""), captured, ko: ko ? toPoint(captured[0] % size, Math.floor(captured[0] / size), size) : null };
}

/** Plays a variation out, numbering the stones that are still there at the end. Stops at a move that does not fit. */
export function playOut(board: Stones, size: number, first: Color, moves: string[]): { board: Stones; numbers: Map<string, number> } {
  const numbers = new Map<string, number>();
  let color = first;
  for (let i = 0; i < moves.length; i++) {
    const next = place(board, size, color, moves[i]);
    if (!next) break;
    board = next.board;
    for (const c of next.captured) numbers.delete(toPoint(c % size, Math.floor(c / size), size));
    if (moves[i] !== "pass") numbers.set(moves[i], i + 1);
    color = other(color);
  }
  return { board, numbers };
}

/** The usual handicap points, in the order they are placed. */
export function handicapPoints(size: number, count: number): string[] {
  if (count < 2 || size < 7) return [];
  const low = size >= 13 ? 3 : 2;
  const high = size - 1 - low;
  const mid = (size - 1) / 2;
  const corners = [[high, low], [low, high], [high, high], [low, low]];
  const sides = [[low, mid], [high, mid]];
  const ends = [[mid, high], [mid, low]];
  let spots = corners.slice(0, Math.min(count, 4));
  if (count >= 6) spots = [...corners, ...sides];
  if (count >= 8) spots = [...corners, ...sides, ...ends];
  if (count === 5 || count === 7 || count >= 9) spots = [...spots, [mid, mid]];
  return spots.map(([x, y]) => toPoint(x, y, size));
}

/**
 * The position before a move of the current line, worked out from the moves. Set-up stones are not
 * in the line, so the replay is trusted only when it also reproduces the position on screen.
 */
export function boardBefore(view: GameView, moveNumber: number): Stones | null {
  const size = view.info.size;
  let board = emptyBoard(size);
  for (const p of handicapPoints(size, view.info.handicap)) board = place(board, size, "black", p)?.board ?? board;
  let before: Stones | null = null;
  for (const m of view.line.slice(0, view.moveNumber)) {
    if (m.number === moveNumber) before = board;
    const next = place(board, size, m.color, m.point);
    if (!next) return null;
    board = next.board;
  }
  return board === view.board ? before : null;
}

/** The number to write on each stone: the last move played there. */
export function stoneNumbers(line: MoveItem[], moveNumber: number): Map<string, number> {
  return new Map(line.slice(0, moveNumber).filter((m) => m.point !== "pass").map((m) => [m.point, m.number]));
}

/** "B+3.7", "W+0.4" or "Even". */
export function lead(score: number): string {
  const v = Math.abs(score).toFixed(1);
  return v === "0.0" ? "Even" : `${score > 0 ? "B" : "W"}+${v}`;
}

/** "12k" to "12 kyu"; anything else is shown as it is written. */
export function rankText(rank: string): string {
  const m = /^(\d+)\s*([kdp])/i.exec(rank);
  return m ? `${m[1]} ${{ k: "kyu", d: "dan", p: "pro" }[m[2].toLowerCase() as "k" | "d" | "p"]}` : rank;
}

/** "B+R" to "Black won by resignation". */
export function resultText(result: string): string {
  const m = /^([BW])\+(.*)$/i.exec(result.trim());
  if (!m) return result === "0" || /^(draw|jigo)$/i.test(result) ? "Draw" : "";
  const how = m[2].toUpperCase();
  const who = `${m[1].toUpperCase() === "B" ? "Black" : "White"} won`;
  if (how === "R" || how.startsWith("RESIGN")) return `${who} by resignation`;
  if (how === "T" || how.startsWith("TIME")) return `${who} on time`;
  if (how === "F" || how.startsWith("FORFEIT")) return `${who} by forfeit`;
  return /^\d/.test(how) ? `${who} by ${Number.parseFloat(how)}` : who;
}

/** "1846-09-11,14,15" to "11 September 1846". Records often hold only a year, or words. */
export function dateText(date: string): string {
  const m = /^(\d{4})-(\d\d)(?:-(\d\d))?/.exec(date);
  if (!m) return date;
  const day = new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3] ?? 1)));
  if (Number.isNaN(day.getTime())) return date;
  return new Intl.DateTimeFormat("en-GB", { timeZone: "UTC", year: "numeric", month: "long", ...(m[3] && { day: "numeric" }) }).format(day);
}

/** A game played here that is still going on. */
export const isLive = (view: Pick<GameView, "kind" | "ended">) => view.kind === "play" && !view.ended;

/** Whether the side to move is a person at this computer. */
export const mayPlay = (view: Pick<GameView, "twoPeople" | "toPlay" | "you">) => !!view.twoPeople || view.toPlay === view.you;

/** "Anna (Black)", or just "Black" when there is no name that says more. */
export function playerText({ info }: Pick<GameView, "info">, color: Color): string {
  const name = info[color];
  return name && name !== colorName(color) ? `${name} (${colorName(color)})` : colorName(color);
}

/** What giving up means. Of two people it is the one whose turn it is. */
export const resignText = (view: Pick<GameView, "info" | "twoPeople" | "toPlay">) =>
  view.twoPeople ? `${playerText(view, view.toPlay)} resigns and ${playerText(view, other(view.toPlay))} wins. You can still look at the game and review it.` : "Your opponent wins. You can still look at the game and review it.";

/**
 * The stones to mark because they lost points. In a game of your own, "mistake" is always your stone; a bad
 * reply is a chance. The opponent may have answered already, so the stone before the last one counts too. Two
 * people both see the board, so either of the last two stones is somebody's mistake.
 */
export function costly(view: Pick<GameView, "line" | "moveNumber" | "you" | "board" | "info" | "kind" | "ended" | "twoPeople">): { mistakes: string[]; chance: string | null } {
  const { size } = view.info;
  const bad = view.line.slice(Math.max(0, view.moveNumber - 2), view.moveNumber).reverse().filter((m) => {
    const at = toXY(m.point, size);
    return (m.verdict === "mistake" || m.verdict === "blunder") && at && view.board[at.y * size + at.x] !== ".";
  });
  const points = (list: MoveItem[]) => list.map((m) => m.point);
  if (!isLive(view)) return { mistakes: points(bad.slice(0, 1)), chance: null };
  if (view.twoPeople) return { mistakes: points(bad), chance: null };
  return { mistakes: points(bad.filter((m) => m.color === view.you).slice(0, 1)), chance: bad.find((m) => m.color !== view.you)?.point ?? null };
}

export interface Shown { territory: boolean; opportunities: boolean; danger: boolean; bestMoves: boolean }

/**
 * What the board may show now. During a game the layers wait for a hint unless the person wants them
 * always, so that looking at the board does not give the answer away. A record shows them at once. `peek` is the T key.
 */
export function shownLayers(view: GameView, settings: Settings, hint: Hint | null, peek: boolean | null): Shown {
  const { layers } = settings;
  const always = settings.layersWhilePlaying === "always" || !isLive(view);
  const open = always || hint !== null;
  return {
    territory: peek ?? (open && layers.territory),
    opportunities: (open || settings.coach === "guided") && layers.opportunities && view.facts?.phase !== "finished",
    danger: open && layers.danger,
    // A first hint says where, not what: only a full answer may put moves on the board.
    bestMoves: layers.bestMoves && always,
  };
}
