// Where the person is in the library. Kept here so that coming back from a game or from
// "Find games" shows the same shelf, search and scroll position.
import { useEffect, useState, useSyncExternalStore } from "react";
import { api, on } from "../../lib/backend";
import type { LibraryPage, LibraryQuery, Shelf } from "../../lib/types";

export interface Place { shelf: Shelf | null; collection: string | null; text: string; size: number | null }

let place: Place = { shelf: null, collection: null, text: "", size: null };
let scroll = 0;
const listeners = new Set<() => void>();
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};
export function setPlace(patch: Partial<Place>) {
  place = { ...place, ...patch };
  scroll = 0;
  listeners.forEach((l) => l());
}
export const usePlace = () => useSyncExternalStore(subscribe, () => place);
export const savedScroll = { get: () => scroll, set: (y: number) => void (scroll = y) };

export const ANY: LibraryQuery = { shelf: null, text: "", collection: null, size: null, offset: 0, limit: 1 };

/** Goes up when the library changes. An import of many games reports many changes: they are taken together. */
export function useLibraryVersion(): number {
  const [version, setVersion] = useState(0);
  useEffect(() => {
    let timer = 0;
    const off = on("library://changed", () => {
      timer ||= window.setTimeout(() => {
        timer = 0;
        setVersion((v) => v + 1);
      }, 300);
    });
    return () => {
      off();
      clearTimeout(timer);
    };
  }, []);
  return version;
}

export interface Counts { all: number; local: number; collections: LibraryPage["collections"] }
/** Null until known. */
export function useCounts(version: number): Counts | null {
  const [counts, setCounts] = useState<Counts | null>(null);
  useEffect(() => {
    let old = false;
    Promise.all([api.libraryList(ANY), api.libraryList({ ...ANY, shelf: "local" })]).then(
      ([all, local]) => !old && setCounts({ all: all.total, local: local.total, collections: all.collections }),
      () => {}, // The list itself shows what went wrong.
    );
    return () => void (old = true);
  }, [version]);
  return counts;
}
