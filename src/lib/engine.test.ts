import { expect, test } from "vitest";
import { judgingSays } from "./engine";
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
