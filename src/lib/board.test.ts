import { describe, expect, it } from "vitest";
import { boardBefore, costly, dateText, emptyBoard, handicapPoints, lead, place, playOut, resultText, shownLayers, toPoint, toXY } from "./board";
import type { Color, GameView, MoveItem, Settings } from "./types";

const put = (size: number, moves: string[]) =>
  moves.reduce((b, m) => place(b, size, m[0] === "B" ? "black" : "white", m.slice(1))!.board, emptyBoard(size));
const at = (board: string, size: number, p: string) => board[toXY(p, size)!.y * size + toXY(p, size)!.x];

describe("points", () => {
  it("has no column I and counts rows from the bottom", () => {
    expect(toXY("J1", 19)).toEqual({ x: 8, y: 18 });
    expect(toPoint(8, 0, 19)).toBe("J19");
    expect(toXY("I5", 19)).toBeNull();
    expect(toXY("K10", 9)).toBeNull();
    expect(toXY("pass", 19)).toBeNull();
  });
});

describe("rules for previews", () => {
  it("captures a group, not one stone, and refuses suicide", () => {
    const board = put(9, ["WA1", "WB1", "BA2", "BB2"]);
    const taken = place(board, 9, "black", "C1")!;
    expect(taken.captured).toHaveLength(2);
    expect(at(taken.board, 9, "A1")).toBe(".");
    expect(place(put(9, ["BA2", "BB1"]), 9, "white", "A1")).toBeNull();
  });
  it("names the ko point only when the capture can be taken back at once", () => {
    const shape = put(9, ["BC5", "BD6", "BD4", "WF5", "WE6", "WE4", "WD5"]);
    expect(place(shape, 9, "black", "E5")!.ko).toBe("D5");
    expect(place(put(9, ["WA1", "BA2"]), 9, "black", "B1")!.ko).toBeNull();
  });
  it("drops the number of a stone that is captured on the way", () => {
    const { numbers, board } = playOut(put(9, ["BA2"]), 9, "white", ["A1", "B1", "E5"]);
    expect([...numbers]).toEqual([["B1", 2], ["E5", 3]]);
    expect(at(board, 9, "A1")).toBe(".");
  });
});

const view = (moves: string[], over: Partial<GameView> & { handicap?: number } = {}): GameView => {
  const line = moves.map((m, i) => ({ node: i + 1, number: i + 1, color: (m[0] === "B" ? "black" : "white") as Color, point: m.slice(1) }) as MoveItem);
  const start = handicapPoints(9, over.handicap ?? 0).map((p) => `B${p}`);
  return { info: { size: 9, handicap: over.handicap ?? 0 }, line, moveNumber: moves.length, board: put(9, [...start, ...moves]), kind: "play", ended: false, ...over } as GameView;
};

describe("the position before a move", () => {
  it("brings captured stones back", () => {
    const before = boardBefore(view(["WA1", "BA2", "WE5", "BB1"]), 4)!;
    expect(at(before, 9, "A1")).toBe("O");
    expect(at(before, 9, "B1")).toBe(".");
  });
  it("knows handicap stones, and gives up when the board has stones it cannot explain", () => {
    expect(at(boardBefore(view(["WE5", "BA1"], { handicap: 2 }), 1)!, 9, handicapPoints(9, 2)[0])).toBe("X");
    expect(boardBefore(view(["BE5"], { board: put(9, ["BE5", "WA9"]) }), 1)).toBeNull();
  });
  it("places the usual handicap stones", () => {
    expect(handicapPoints(19, 5)).toEqual(["Q16", "D4", "Q4", "D16", "K10"]);
    expect(new Set(handicapPoints(19, 9)).size).toBe(9);
    expect(handicapPoints(19, 6)).not.toContain("K10");
  });
});

describe("what the board gives away", () => {
  const all = { territory: true, opportunities: true, danger: true, bestMoves: true };
  const settings = (over: Partial<Settings>) => ({ layers: all, layersWhilePlaying: "hint", coach: "mistakes", ...over }) as Settings;
  const hint = { step: "area" } as never;
  it("shows nothing before a hint, and never the best moves because of one", () => {
    expect(Object.values(shownLayers(view([]), settings({}), null, null))).toEqual([false, false, false, false]);
    expect(shownLayers(view([]), settings({}), hint, null)).toEqual({ ...all, bestMoves: false });
  });
  it("shows the layers of a record at once", () => {
    expect(shownLayers(view([], { kind: "record" }), settings({}), null, null)).toEqual(all);
    expect(shownLayers(view([], { ended: true }), settings({}), null, null).territory).toBe(true);
    const over = view([], { ended: true, facts: { phase: "finished" } as GameView["facts"] });
    expect(shownLayers(over, settings({}), null, null).opportunities).toBe(false); // Nothing is left to look for.
  });
  it("lets the T key win over the layers", () => {
    expect(shownLayers(view([]), settings({}), null, true).territory).toBe(true);
    expect(shownLayers(view([]), settings({ layersWhilePlaying: "always" }), null, false).territory).toBe(false);
  });
});

it("reads results, dates and scores the way records write them", () => {
  expect(["B+R", "W+T", "B+2.50", "W+", "0", "?"].map(resultText)).toEqual(["Black won by resignation", "White won on time", "Black won by 2.5", "White won", "Draw", ""]);
  expect(["1846-09-11,14,15", "1846-09", "1846", "summer 1846"].map(dateText)).toEqual(["11 September 1846", "September 1846", "1846", "summer 1846"]);
  expect([3.66, -0.4, 0.04].map(lead)).toEqual(["B+3.7", "W+0.4", "Even"]);
});

it("marks a bad reply as a chance, and only the person's own stone as a mistake", () => {
  const move = (color: Color, point: string, verdict: MoveItem["verdict"]) => ({ color, point, verdict }) as MoveItem;
  const game = (line: MoveItem[], over: Partial<GameView> = {}) =>
    ({ kind: "play", ended: false, you: "black", moveNumber: line.length, line, info: { size: 9 }, board: "X".repeat(81), ...over }) as unknown as GameView;
  const theirs = [move("black", "C3", "good"), move("white", "E5", "blunder")];
  expect(costly(game(theirs))).toEqual({ mistakes: [], chance: "E5" });
  expect(costly(game([move("black", "C3", "mistake"), move("white", "E5", "blunder")]))).toEqual({ mistakes: ["C3"], chance: "E5" });
  // In a record nobody is "you".
  expect(costly(game(theirs, { kind: "record", you: null }))).toEqual({ mistakes: ["E5"], chance: null });
  // Two people at one computer: both of the last two may be mistakes, and nobody's chance is pointed out.
  const both = [move("black", "G7", "blunder"), move("black", "C3", "mistake"), move("white", "E5", "blunder")];
  expect(costly(game(both, { twoPeople: true, you: null }))).toEqual({ mistakes: ["E5", "C3"], chance: null });
  expect(costly(game(both, { twoPeople: true, you: null, ended: true }))).toEqual({ mistakes: ["E5"], chance: null });
  expect(costly(game(theirs, { board: ".".repeat(81) }))).toEqual({ mistakes: [], chance: null });
});
