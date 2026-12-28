import { expect, test, vi } from "vitest";
import type { LibraryGame, MoveItem } from "../../lib/types";

vi.mock("../../lib/backend", () => ({ api: {}, errorText: String, on: () => () => {}, inTauri: false }));
const { gameAt, PAGE, pagesFor, withPage } = await import("./pages");
const { isGameLink } = await import("./Ogs");
const { scoreLine } = await import("./Turns");

test("a long list holds only pages near the view", () => {
  expect(pagesFor(PAGE - 1, PAGE + 1, 100_000)).toEqual([0, 1]);
  expect(pagesFor(99_990, 100_010, 100_000)).toEqual([Math.floor(99_999 / PAGE)]);
  let pages: ReadonlyMap<number, LibraryGame[]> = new Map();
  for (let p = 0; p < 200; p++) pages = withPage(pages, p, [{ id: `first of ${p}` } as LibraryGame]);
  expect(pages.size).toBeLessThan(40);
  const cache = { key: "", total: 100_000, pages };
  expect(gameAt(cache, 199 * PAGE)?.id).toBe("first of 199");
  expect(gameAt(cache, 0)).toBeUndefined();
});

test("a link goes to the import, a name to the search", () => {
  expect(isGameLink("https://online-go.com/game/12345")).toBe(true);
  expect(isGameLink("https://online-go.com/player/12345")).toBe(false);
  expect(isGameLink("shusaku 1846")).toBe(false);
});

test("the score line has a gap where a move is not analysed, and Black's lead points up", () => {
  const line = [5, 8, null, -30].map((scoreAfter, i) => ({ number: i + 1, scoreAfter }) as MoveItem);
  expect(scoreLine(line)).toEqual({ path: "M1 -5.0L2 -8.0M4 30.0", top: 30 });
});
