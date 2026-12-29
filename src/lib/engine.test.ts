import { expect, test } from "vitest";
import { canCheck, judgingSays, shortLooks } from "./engine";
import type { EngineStatus } from "./types";

const engine = (light: boolean, seconds: number | null) => ({ state: "ready", judging: { light, seconds } }) as EngineStatus;

test("says which way of checking is in use and why", () => {
  expect(judgingSays("automatic", 40, engine(true, 4.1))).toMatch(/^Light\. A check takes about 4 seconds on this computer\./);
  expect(judgingSays("automatic", 40, engine(false, 0.4))).toMatch(/^Thorough\. A check takes less than a second on this computer\./);
  expect(judgingSays("automatic", 40, engine(false, 1.3))).toContain("about 1 second on");
  expect(judgingSays("thorough", 40, engine(false, 4.1))).toMatch(/^Thorough\. A check takes about 4 seconds/);
});

test("claims no time before one was measured", () => {
  for (const e of [null, engine(false, null)]) expect(judgingSays("automatic", 40, e)).toBe("Thorough, until it is known how long a check takes on this computer");
  expect(judgingSays("light", 40, null)).toMatch(/^Light\. Moves get/);
  expect(judgingSays("thorough", 40, null)).toBe("Thorough. Every move gets the full look");
  expect(judgingSays("automatic", 40, engine(true, null))).toMatch(/^Light\. Checks were slow/);
});

test("with very few visits there is nothing to save", () => {
  expect(judgingSays("light", 4, engine(false, 1))).toMatch(/^Thorough/);
});

test("promises no check when the strong network does not run", () => {
  expect(canCheck(null)).toBe(true);
  expect(canCheck({ ...engine(true, 4), checkedAvailable: true })).toBe(true);
  expect(canCheck({ ...engine(true, 4), checkedAvailable: false, message: "The strong network does not run." })).toBe(false);
  expect(canCheck({ ...engine(true, 4), state: "failed", checkedAvailable: true })).toBe(false);
});

test("says what a short look is worth", () => {
  expect(shortLooks(1, true)).toMatch(/^1 move got a short look only/);
  expect(shortLooks(12, true)).toMatch(/^12 moves got .* can miss a mistake.* Go to a move/);
  expect(shortLooks(12, false)).not.toContain("Go to");
});
