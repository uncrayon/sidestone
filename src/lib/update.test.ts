import { beforeEach, expect, it, vi } from "vitest";
import type { GameView, Settings, UpdateStatus } from "./types";

const kept = new Map<string, string>();
vi.stubGlobal("localStorage", { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) });
vi.mock("./backend", () => ({ api: {}, errorText: String, on: () => () => {}, inTauri: false }));
const { notice, putOffFor, readPutOff } = await import("./update");
const { ownNews, readNews, sawVersion, VERSION } = await import("./whatsNew");
const { betweenGames } = await import("../components/Update");
const { lookedText } = await import("../components/settings/format");
beforeEach(() => kept.clear());

const settings = { lookForUpdates: true } as Settings;
const news = (version: string, ready = false): UpdateStatus => ({ lookedAt: 1, found: { version, notes: "", page: "", file: null, byItself: true, ready } });
const HOUR = 3_600_000;

it("speaks up about a newer version, keeps it down after Later, and is silent after Skip", () => {
  expect(notice(null, settings, null)).toBe(null);
  expect(notice({ lookedAt: 1, found: null }, settings, null)).toBe(null);
  expect(notice(news("1.0.0"), settings, null)).toBe("loud");
  expect(notice(news("1.0.0"), { lookForUpdates: false } as Settings, null)).toBe(null);

  expect(notice(news("1.0.0", true), { lookForUpdates: false } as Settings, null)).toBe("loud");

  const later = putOffFor("1.0.0", false, 1000);
  expect(readPutOff()).toEqual(later);
  expect(notice(news("1.0.0"), settings, later, 1000 + HOUR)).toBe("quiet");
  expect(notice(news("1.0.0"), settings, later, 1000 + 73 * HOUR)).toBe("loud");
  expect(notice(news("1.0.0"), settings, { version: "1.0.0", until: 1e15 }, 1000)).toBe("loud");

  const skipped = putOffFor("1.0.0", true);
  expect(notice(news("1.0.0"), settings, skipped)).toBe(null);
  // The next version is another matter, and so is one that was downloaded all the same.
  expect(notice(news("1.1.0"), settings, skipped)).toBe("loud");
  expect(notice(news("1.0.0", true), settings, later, 1000)).toBe("loud");
});

it("does not trip over what lies in the storage", () => {
  for (const bad of ["{", "3", "{}", '{"version":1,"until":2}', '{"version":"1.0.0","until":"x"}']) {
    kept.set("sidestone.update", bad);
    expect(readPutOff()).toBe(null);
  }
});

it("reads what is new as plain text, without the part about downloading", () => {
  const parts = readNews("Intro.\n\n## Download\n\n- **macOS**: x\n\n## New\n\n- **Two people.** See [here](https://example.com) `now`.\n* <img src=x onerror=alert(1)>\nnot an item\n\n## Repaired\r\n- One.\r\n\n## New\n");
  expect(parts).toEqual([
    { title: "New", items: [{ lead: "Two people.", text: "See here now." }, { lead: "", text: "<img src=x onerror=alert(1)>" }] },
    { title: "Repaired", items: [{ lead: "", text: "One." }] },
  ]);
  expect(readNews("## New\n" + "- x\n".repeat(50))[0].items.length).toBe(12);
  expect(readNews("")).toEqual([]);
});

it("has the news of its own version", async () => {
  const parts = await ownNews();
  expect(parts.map((p) => p.title)).toContain("New");
});

it("notices the first start after an update, and only that", () => {
  expect(sawVersion()).toBe(false);
  expect(sawVersion()).toBe(false);
  kept.set("sidestone.version", "0.0.1");
  expect(sawVersion()).toBe(true);
  expect(sawVersion()).toBe(false);
  // Coming from 0.2.0, which left no number.
  kept.clear();
  kept.set("sidestone.welcomed", "yes");
  expect(sawVersion()).toBe(true);
  expect(kept.get("sidestone.version")).toBe(VERSION);
});

it("shows the card only where nobody plays", () => {
  const game = (kind: string, ended: boolean) => ({ kind, ended }) as GameView;
  expect([null, game("play", true), game("play", false), game("record", false), game("record", true)].map(betweenGames)).toEqual([true, true, false, false, false]);
});

it("says when it last looked", () => {
  const now = new Date(2027, 0, 5, 12, 0);
  const at = (d: Date) => lookedText(d.getTime() / 1000, now);
  expect(lookedText(null)).toBe("Not looked yet");
  expect(at(new Date(2027, 0, 5, 9, 2))).toBe("Last looked: today, 09:02");
  expect(at(new Date(2027, 0, 4, 23, 59))).toBe("Last looked: yesterday, 23:59");
});
