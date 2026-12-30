import { expect, it, vi } from "vitest";
import type { EngineStatus, GameView } from "./types";

// The panel reaches the window through the store. Here only its words are asked for.
vi.mock("./backend", () => ({ api: {}, on: () => () => {}, errorText: String, inTauri: false }));
const { mayPlay, playerText, resignText } = await import("./board");
const { goesWithout } = await import("./engine");
const { suggestions } = await import("./suggest");
const { checkingText } = await import("../components/PositionPanel");

const game = (over: Partial<GameView> = {}) =>
  ({ kind: "play", ended: false, twoPeople: true, you: null, toPlay: "white", info: { black: "Anna", white: "Ben" }, moveNumber: 0, line: [], facts: null, ...over }) as unknown as GameView;

it("lets whoever is to move play, but against Sidestone only the person", () => {
  expect([game(), game({ toPlay: "black" })].map(mayPlay)).toEqual([true, true]);
  const against = { twoPeople: false, you: "black" } as const;
  expect([game(against), game({ ...against, toPlay: "black" })].map(mayPlay)).toEqual([false, true]);
});

it("says who gives up and who wins", () => {
  expect(resignText(game())).toMatch(/^Ben \(White\) resigns and Anna \(Black\) wins\./);
  const unnamed = { black: "Black", white: "" } as GameView["info"];
  expect(resignText(game({ info: unnamed, toPlay: "black" }))).toMatch(/^Black resigns and White wins\./);
  expect(resignText(game({ twoPeople: false, you: "black" }))).toMatch(/^Your opponent wins\./);
  // Somebody who plays White and is called Black is still told apart.
  expect(playerText(game({ info: { black: "", white: "Black" } as GameView["info"] }), "white")).toBe("Black (White)");
});

it("speaks to nobody in particular when two people read it", () => {
  const facts = { phase: "middle", groups: [{ color: "white", status: "atari", stones: ["C3"] }] } as unknown as GameView["facts"];
  const line = [{ color: "white", verdict: "blunder" }] as GameView["line"];
  const all = [suggestions(game({ facts, line, moveNumber: 1 })), suggestions(game({ ended: true }))].flat();
  expect(all).toEqual(["Why does that move lose points?", "Can the stone at C3 be saved?", "Where did the game turn?", "What should each side practise?"]);
  expect(checkingText({ point: "S14", color: "black" }, true)).toBe("Checking the move at S14");
  expect(checkingText({ point: "pass", color: "white" }, true)).toBe("Checking White's pass");
  expect(checkingText({ point: "S14", color: "black" }, false)).toBe("Checking your move at S14");
});

it("says before the game what is missing, and nothing when all is there", () => {
  const engine = (over: Partial<EngineStatus>) => ({ state: "ready", checkedAvailable: true, ...over }) as EngineStatus;
  expect(goesWithout(engine({}))).toBeNull();
  // It has not answered yet: nothing is known to be missing.
  expect(goesWithout(null)).toBeNull();
  for (const state of ["missing", "failed"] as const) expect(goesWithout(engine({ state }))).toMatch(/You can play without it.*no score.*no notes on mistakes/);
  for (const state of ["starting", "tuning"] as const) expect(goesWithout(engine({ state }))).toMatch(/as soon as it runs/);
  expect(goesWithout(engine({ checkedAvailable: false }))).toMatch(/strong network/);
});
