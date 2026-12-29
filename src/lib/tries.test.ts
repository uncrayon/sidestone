import { expect, it } from "vitest";
import { tryText } from "./tries";
import type { GameView, MoveItem } from "./types";

const trying = { number: 2, point: "A1", loss: 9.2 };
const after = (move: Partial<MoveItem> | null) => ({ variation: move !== null, line: [{}, { point: "C3", verdict: null, loss: null, ...move }] }) as unknown as GameView;

it("says what to do, waits for the engine, and then judges the move that was tried", () => {
  expect(tryText(trying, after(null), true)).toBe("Find a better move than A1, and play it on the board. A1 cost about 9 points.");
  expect(tryText(trying, after({}), true)).toBe("Checking C3 with KataGo…");
  expect(tryText(trying, after({}), false)).toBe("The strong network is needed to say how good C3 is.");
  expect(tryText(trying, after({ verdict: "good", loss: 0.4 }), true)).toBe("Well found. C3 is a good move here.");
  expect(tryText(trying, after({ verdict: "slack", loss: 3 }), true)).toBe("C3 costs about 3 points. That is better than A1, but there is still more.");
  expect(tryText(trying, after({ verdict: "mistake", loss: 8.9 }), true)).toBe("C3 costs about 9 points, so it is no better. Try another one.");
});
