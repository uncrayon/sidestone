// Reads a long list of games in pages, only where the person looks. 100,000 games stay on the Rust side.
import { useCallback, useEffect, useRef, useState } from "react";
import { api, errorText } from "../../lib/backend";
import type { LibraryGame, LibraryQuery } from "../../lib/types";

export const PAGE = 60;
/** Pages kept in memory; the ones furthest from view go first. */
const KEEP = 24;

export interface Cache { key: string; total: number; pages: ReadonlyMap<number, LibraryGame[]> }
export const gameAt = (c: Cache, i: number): LibraryGame | undefined => c.pages.get(Math.floor(i / PAGE))?.[i % PAGE];

export const pagesFor = (from: number, to: number, total: number): number[] => {
  const last = Math.min(to, total) - 1;
  const out: number[] = [];
  for (let p = Math.floor(Math.max(0, from) / PAGE); p <= Math.floor(last / PAGE); p++) out.push(p);
  return out;
};

/** Adds a page and drops those furthest from it. */
export function withPage(pages: Cache["pages"], page: number, games: LibraryGame[]): Map<number, LibraryGame[]> {
  const next = new Map(pages).set(page, games);
  while (next.size > KEEP) next.delete([...next.keys()].reduce((a, b) => (Math.abs(b - page) > Math.abs(a - page) ? b : a)));
  return next;
}

/** `version` goes up when the library changes: the pages in view are then read again, without a flicker. */
export function useGames(query: Omit<LibraryQuery, "offset" | "limit">, version: number) {
  const { shelf, text, collection, size } = query;
  const key = JSON.stringify([shelf, text, collection, size]);
  const [cache, setCache] = useState<Cache | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tries, setTries] = useState(0);
  const view = useRef({ key, pages: [0] });
  const generation = useRef(0);
  const pending = useRef(new Set<number>());
  const read = useCallback((page: number) => api.libraryList({ shelf, text, collection, size, offset: page * PAGE, limit: PAGE }), [shelf, text, collection, size]);

  useEffect(() => {
    const now = ++generation.current;
    pending.current.clear();
    if (view.current.key !== key) view.current = { key, pages: [0] };
    const wanted = view.current.pages.length ? view.current.pages : [0];
    Promise.all(wanted.map(read)).then(
      (found) => {
        if (generation.current !== now) return;
        setError(null);
        setCache({ key, total: found[0].total, pages: new Map(found.map((f, i) => [wanted[i], f.games])) });
      },
      (e) => generation.current === now && setError(errorText(e)),
    );
    return () => void generation.current++;
  }, [key, read, version, tries]);

  /** Call with the range on screen. Waits a moment, so that dragging the scroll bar does not read everything on the way. */
  const show = useCallback(
    (from: number, to: number) => {
      if (!cache || cache.key !== key) return;
      const wanted = pagesFor(from, to, cache.total);
      view.current = { key, pages: wanted };
      const now = generation.current;
      const timer = window.setTimeout(() => {
        for (const page of wanted.filter((p) => !cache.pages.has(p) && !pending.current.has(p))) {
          pending.current.add(page);
          read(page).then(
            (r) => generation.current === now && setCache((c) => c && { ...c, total: r.total, pages: withPage(c.pages, page, r.games) }),
            (e) => generation.current === now && setError(errorText(e)),
          ).finally(() => generation.current === now && pending.current.delete(page));
        }
      }, 60);
      return () => clearTimeout(timer);
    },
    [cache, key, read],
  );
  return { cache, error, show, retry: () => setTries((t) => t + 1) };
}
