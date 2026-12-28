import { expect, it } from "vitest";
import { suggestions, yours } from "./suggest";
import type { GameView } from "./types";

it("calls the person's own stones theirs, and only those", () => {
  expect(yours("Urgent. Black's stones here can be cut apart.", "black")).toBe("Urgent. Your stones here can be cut apart.");
  expect(yours("Black can capture here.", "black")).toBe("You can capture here.");
  expect(yours("White's stones here are not safe yet.", "black")).toBe("White's stones here are not safe yet.");
  expect(yours("Black's stones here are in atari.", null)).toBe("Black's stones here are in atari.");
});

it("names the stone it asks about, and keeps quiet when the coach does", () => {
  const view = {
    kind: "play", ended: false, you: "black", moveNumber: 1, line: [{ color: "black", verdict: "blunder" }],
    facts: { phase: "middle", groups: [{ color: "white", status: "atari", stones: ["C3"] }, { color: "black", status: "weak", stones: ["J9", "J8"] }] },
  } as unknown as GameView;
  expect(suggestions(view, "mistakes")).toEqual(["Why was that move bad?", "Can I still save J9?"]);
  expect(suggestions(view, "quiet")).toEqual(["Who is ahead, and why?", "Which groups are weak?"]);
});
