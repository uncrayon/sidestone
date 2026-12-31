// When to say that there is a newer version, and how loudly.
import type { Settings, UpdateStatus } from "./types";

/** `until` in milliseconds since 1970, or null for good. */
export interface PutOff { version: string; until: number | null }

const KEY = "sidestone.update";
const LATER = 3 * 24 * 60 * 60 * 1000;

export function readPutOff(): PutOff | null {
  try {
    const p: unknown = JSON.parse(localStorage.getItem(KEY) ?? "null");
    return p && typeof p === "object" && "version" in p && typeof p.version === "string" && "until" in p && (p.until === null || typeof p.until === "number") ? { version: p.version, until: p.until } : null;
  } catch {
    return null;
  }
}
export function putOffFor(version: string, forGood: boolean, now = Date.now()): PutOff {
  const p = { version, until: forGood ? null : now + LATER };
  localStorage.setItem(KEY, JSON.stringify(p));
  return p;
}

/**
 * "loud": a button in the header, or a card where no game is played. "quiet": the dot on the menu and
 * the line in it. Null: nothing, except in Settings.
 */
export function notice(update: UpdateStatus | null, settings: Settings | null, putOff: PutOff | null, now = Date.now()): "loud" | "quiet" | null {
  const found = update?.found;
  if (!found) return null;
  // Whoever downloaded it wants it.
  if (found.ready) return "loud";
  if (!settings?.lookForUpdates) return null;
  if (putOff?.version !== found.version) return "loud";
  if (putOff.until === null) return null;
  // A clock that was set back must not keep it quiet for years.
  return now < putOff.until && putOff.until - now <= LATER ? "quiet" : "loud";
}
