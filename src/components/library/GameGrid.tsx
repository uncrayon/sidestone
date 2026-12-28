import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import type { LibraryGame } from "../../lib/types";
import { GameCard } from "./GameCard";
import { gameAt, type Cache } from "./pages";
import { savedScroll } from "./place";

const GAP = 12;
const MIN_CARD = 200;
/** Everything on a card but its board: padding, two lines of details, the title and the mark. */
const CARD_REST = 92;
const EXTRA_ROWS = 2;

/** Columns and row height for the width there is. */
export function layout(width: number) {
  const columns = Math.max(1, Math.floor((width + GAP) / (MIN_CARD + GAP)));
  const card = (width - GAP * (columns - 1)) / columns;
  return { columns, row: Math.round(card + CARD_REST) + GAP };
}
export function useWidth(ref: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const read = () => setWidth(el.clientWidth);
    read();
    const watch = new ResizeObserver(read);
    watch.observe(el);
    return () => watch.disconnect();
  }, [ref]);
  return width;
}

export interface CardActions { selected: ReadonlySet<string> | null; onOpen: (g: LibraryGame) => void; onDelete: (g: LibraryGame) => void; onSelect: (g: LibraryGame) => void }

/** One row of cards, for the overview. */
export function GameRow({ games, columns, ...act }: { games: LibraryGame[]; columns: number } & CardActions) {
  return (
    <ul className="view-cards" style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}>
      {games.slice(0, columns).map((g) => (
        <li key={g.id}><GameCard game={g} selected={act.selected ? act.selected.has(g.id) : null} onOpen={act.onOpen} onDelete={act.onDelete} onSelect={act.onSelect} /></li>
      ))}
    </ul>
  );
}

/** All games of a shelf. Only the rows on screen exist; the space of the others is kept by the height. */
export function GameGrid({ cache, scroller, width, show, ...act }: { cache: Cache; scroller: RefObject<HTMLElement | null>; width: number; show: (from: number, to: number) => (() => void) | undefined } & CardActions) {
  const list = useRef<HTMLUListElement>(null);
  const [at, setAt] = useState({ top: 0, height: 800 });
  const { columns, row } = layout(width);
  const rows = Math.ceil(cache.total / columns);
  const focus = useRef<number | null>(null);

  useLayoutEffect(() => {
    const box = scroller.current!;
    let frame = 0;
    const read = () => {
      frame = 0;
      setAt({ top: box.scrollTop - (list.current?.offsetTop ?? 0), height: box.clientHeight });
    };
    const onScroll = () => {
      savedScroll.set(box.scrollTop);
      frame ||= requestAnimationFrame(read);
    };
    box.scrollTop = savedScroll.get();
    read();
    box.addEventListener("scroll", onScroll, { passive: true });
    const watch = new ResizeObserver(read);
    watch.observe(box);
    return () => {
      box.removeEventListener("scroll", onScroll);
      watch.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [scroller, cache.key]);

  const first = Math.max(0, Math.min(rows - 1, Math.floor(at.top / row)) - EXTRA_ROWS);
  const end = Math.min(rows, Math.ceil((at.top + at.height) / row) + EXTRA_ROWS);
  const from = first * columns;
  const to = Math.min(cache.total, end * columns);
  useEffect(() => show(from, to), [show, from, to]);

  // The card to focus may not have been there yet when the key was pressed.
  useEffect(() => {
    if (focus.current === null) return;
    const card = list.current?.querySelector<HTMLElement>(`[data-index="${focus.current}"] .view-card`);
    if (card) {
      focus.current = null;
      card.focus({ preventScroll: true });
    }
  });
  const onKey = (e: KeyboardEvent) => {
    const item = (e.target as Element).closest<HTMLElement>("[data-index]");
    const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns }[e.key];
    if (!item || !by) return;
    const next = Number(item.dataset.index) + by;
    if (next < 0 || next >= cache.total) return;
    e.preventDefault();
    const box = scroller.current!;
    const top = (list.current?.offsetTop ?? 0) + Math.floor(next / columns) * row;
    if (top < box.scrollTop) box.scrollTop = top - GAP;
    else if (top + row > box.scrollTop + box.clientHeight) box.scrollTop = top + row - box.clientHeight;
    focus.current = next;
    setAt({ top: box.scrollTop - (list.current?.offsetTop ?? 0), height: box.clientHeight });
  };

  const cards = [];
  for (let i = from; i < to; i++) {
    const g = gameAt(cache, i);
    cards.push(
      <li key={g?.id ?? `at-${i}`} data-index={i} aria-setsize={cache.total} aria-posinset={i + 1} style={{ height: row - GAP }}>
        {g ? <GameCard game={g} selected={act.selected ? act.selected.has(g.id) : null} onOpen={act.onOpen} onDelete={act.onDelete} onSelect={act.onSelect} /> : <span className="view-card-wait"><span /></span>}
      </li>,
    );
  }
  return (
    <ul ref={list} className="view-cards view-cards-all" style={{ height: Math.max(0, rows * row - GAP), gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, paddingTop: first * row }} onKeyDown={onKey}>
      {cards}
    </ul>
  );
}
