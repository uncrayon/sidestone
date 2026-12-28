import { expect, it } from "vitest";
import { LONGEST_CHECK, replayStep, type ReplayState } from "./replay";
import type { MoveItem } from "./types";

const move = (over: Partial<MoveItem>): MoveItem => ({ node: 5, number: 5, color: "black", point: "C3", verdict: null, loss: null, scoreAfter: null, key: false, ...over });
const at = (over: Partial<ReplayState>) => replayStep({ here: move({}), arrived: true, atEnd: false, stopAtKeyMoves: true, canCheck: true, seconds: 1, shownFor: 0, ...over });

it("stops at a key move even when that is found out only while the move is on the board", () => {
  expect(at({})).toBe(LONGEST_CHECK);
  expect(at({ shownFor: 4000, here: move({ verdict: "blunder", key: true }) })).toBe("stop");
  expect(at({ shownFor: 4000, here: move({ verdict: "good" }) })).toBe(0);
});

it("does not wait for a check that nobody asked for or that cannot come", () => {
  expect(at({ stopAtKeyMoves: false })).toBe(1000);
  expect(at({ canCheck: false })).toBe(1000);
  expect(at({ shownFor: LONGEST_CHECK })).toBe(0);
  expect(at({ arrived: false, here: move({ verdict: "blunder", key: true }) })).toBe(1000);
  expect(at({ atEnd: true })).toBe("stop");
});
