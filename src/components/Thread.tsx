import { Fragment, useLayoutEffect, useMemo, useRef } from "react";
import { colorName, isLive } from "../lib/board";
import { canCheck, noVerdicts } from "../lib/engine";
import { ask, useStore } from "../lib/store";
import type { CoachMode, GameView, ThreadEntry } from "../lib/types";
import { Icon } from "./Icon";
import { HintNote, MoveNote } from "./MoveNote";
import { Rich } from "./Rich";
import { SourceChip } from "./SourceChip";

type AnswerEntry = Extract<ThreadEntry, { kind: "answer" }>;

function Answer({ entry, question }: { entry: AnswerEntry; question: string | null }) {
  const delta = useStore((s) => s.deltas[entry.id]);
  const streaming = entry.status === "streaming";
  const text = streaming ? (delta ?? entry.text) : entry.text;
  const checked = entry.sources.some((s) => s.kind === "engine");
  return (
    <div className="go-answer" aria-busy={streaming}>
      <div className="go-answer-head">
        <Icon name={streaming ? "spinner" : "chat"} />
        <span>{entry.model}{streaming ? (text ? " · writing" : " · thinking") : entry.unread ? " · not fully checked" : checked ? " · based on KataGo" : ""}</span>
      </div>
      <Rich text={text} moveNumber={entry.moveNumber} />
      {entry.sources.length > 0 && <div className="sources">{entry.sources.map((s, i) => <SourceChip key={i} {...s} />)}</div>}
      {entry.dropped > 0 && !streaming && (
        <p className="go-caption go-dim dropped"><Icon name="alert" />{entry.dropped === 1 ? "One sentence was left out. It did" : `${entry.dropped} sentences were left out. They did`} not match the board or the engine.</p>
      )}
      {entry.unread && !streaming && <p className="go-caption go-dim dropped"><Icon name="alert" />Sidestone reads claims only in English. Here it checked the points and the numbers.</p>}
      {entry.status === "stopped" && <p className="go-caption go-dim">Stopped.</p>}
      {entry.status === "failed" && (
        <div className="failed" role="alert">
          <p><Icon name="alert" /> {entry.error ?? "The model did not answer."}</p>
          {question && <button className="go-btn go-btn-small" onClick={() => ask(question)}><Icon name="retry" />Ask again</button>}
        </div>
      )}
    </div>
  );
}

const WAITING: Record<CoachMode, [play: string, record: string]> = {
  quiet: ["The coach stays quiet during this game. Ask a question at any time, or review the game at the end.", "Step through the game. Ask about any position."],
  mistakes: ["Play your move. The coach speaks up when a move costs a lot.", "Step through the game. Notes on key moves appear here."],
  guided: ["Play your move. The coach points at areas and comments when your move has a point worth knowing.", "Step through the game. A note on each move appears here."],
};

/** To two people: they share this pane, so nobody is "you" alone. */
const WAITING_TWO: Record<CoachMode, string> = {
  quiet: "The coach stays quiet during this game. Ask a question at any time, or review the game at the end.",
  mistakes: "Take turns on the board. The coach speaks up when a move of either side costs a lot.",
  guided: "Take turns on the board. The coach points at areas and comments when a move has a point worth knowing.",
};

export function Thread({ view, mode }: { view: GameView; mode: CoachMode }) {
  const hint = useStore((s) => s.hint);
  const without = useStore((s) => noVerdicts(s.engine));
  const able = useStore((s) => canCheck(s.engine));
  const streamed = useStore((s) => s.deltas);
  const trying = useStore((s) => s.trying?.number);
  const ref = useRef<HTMLDivElement>(null);
  const seen = useRef<{ ids: Set<string>; node: number } | null>(null);
  const follow = useRef(true);
  const tall = useRef(0);

  // In the order of the game: a question about an earlier move belongs next to that move.
  const entries = useMemo(() => [...view.thread].sort((a, b) => a.moveNumber - b.moveNumber), [view.thread]);
  const hintAfter = entries.filter((e) => e.moveNumber <= view.moveNumber).length;

  useLayoutEffect(() => {
    const box = ref.current!;
    const reveal = (id: string, end: boolean) => {
      const el = box.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`);
      if (!el) return;
      const top = el.offsetTop; // From the top of the box: .go-thread is the offset parent.
      const bottom = top + el.offsetHeight - box.clientHeight + 18;
      box.scrollTop = end ? Math.min(top - 18, bottom) < 0 ? 0 : bottom : Math.max(0, top - 46);
    };
    const before = seen.current;
    const fresh = view.thread.filter((e) => !before?.ids.has(e.id));
    const newest = fresh[fresh.length - 1];
    seen.current = { ids: new Set(view.thread.map((e) => e.id)), node: view.node };
    if (hint) reveal("hint", true);
    else if (newest) {
      follow.current = true;
      reveal(newest.id, true);
    } else if (before && before.node !== view.node) {
      // Before a move that is tried again, its note says what to look for.
      const about = trying === view.moveNumber + 1 ? trying : view.moveNumber;
      const here = entries.find((e) => e.moveNumber === about);
      if (here) reveal(here.id, false);
    }
  }, [view.thread, view.node, hint, trying]);

  // While the last entry grows (an answer being written, a note reworded), or the room for it
  // shrinks, stay at its end unless the person scrolled up to read.
  const newest = view.thread[view.thread.length - 1];
  const last = newest === entries[entries.length - 1] ? newest : undefined;
  useLayoutEffect(() => {
    const box = ref.current!;
    if (!last) return;
    const stay = () => {
      if (follow.current) box.scrollTop = box.scrollHeight;
    };
    if (!hint || (last.kind === "answer" && last.status === "streaming")) stay();
    const room = new ResizeObserver(stay);
    room.observe(box);
    room.observe(box.querySelector(`[data-id="${CSS.escape(last.id)}"]`)!);
    return () => room.disconnect();
  }, [streamed, last?.id, last?.kind === "answer" && last.status]);

  const waiting = () => {
    if (without && mode !== "quiet") return "The coach can't judge a move without the strong network. Hints and the score come from a quick look.";
    if (!view.twoPeople || !isLive(view)) return WAITING[mode][isLive(view) ? 0 : 1];
    return able || mode === "quiet" ? WAITING_TWO[mode] : "Take turns on the board. The coach can't judge a move without the engine, so it says nothing until that runs.";
  };
  let question: string | null = null;
  const row = (e: ThreadEntry, i: number) => {
    if (e.kind === "question") question = e.text;
    return (
      <Fragment key={e.id}>
        {entries[i - 1]?.moveNumber !== e.moveNumber && <div className="go-divider">{e.moveNumber === 0 ? "Start" : `Move ${e.moveNumber}`}</div>}
        <div data-id={e.id} className="entry">
          {e.kind === "note" ? <MoveNote entry={e} view={view} /> : e.kind === "question" ? <div className="go-ask">{e.text}</div> : <Answer entry={e} question={question} />}
        </div>
      </Fragment>
    );
  };
  return (
    <div className="go-thread" ref={ref} role="log" aria-label="Notes and answers" tabIndex={0}
      onScroll={({ currentTarget: box }) => {
        // The room for the thread changed, as when longer suggestions take a second row. Nobody scrolled.
        if (box.clientHeight !== tall.current) return void (tall.current = box.clientHeight);
        follow.current = box.scrollHeight - box.scrollTop - box.clientHeight < 60;
      }}>
      {entries.slice(0, hintAfter).map(row)}
      {hint && (
        <>
          <div className="go-divider">{isLive(view) ? `${view.twoPeople ? `${colorName(view.toPlay)} to play` : "Your turn"} · move ${view.moveNumber + 1}` : `After move ${view.moveNumber}`}</div>
          <div data-id="hint" className="entry"><HintNote value={hint} moveNumber={view.moveNumber} /></div>
        </>
      )}
      {entries.slice(hintAfter).map((e, i) => row(e, i + hintAfter))}
      {entries.length === 0 && !hint && <p className="go-dim empty-thread">{waiting()}</p>}
    </div>
  );
}
