import { useMemo, useState, type KeyboardEvent, type PointerEvent } from "react";
import { lead } from "../../lib/board";
import { phaseName } from "../PositionPanel";
import type { Color, MoveItem, Review } from "../../lib/types";

const LEAST = 10;
/** One bad position late in the game must not flatten the rest. */
const MOST = 60;

/** The line of the score, broken where a move is not analysed yet, and the scale that fits it. */
export function scoreLine(line: MoveItem[]): { path: string; top: number } {
  const top = Math.max(LEAST, ...line.map((m) => Math.min(MOST, Math.abs(m.scoreAfter ?? 0))));
  let path = "";
  let pen = false;
  for (const m of line) {
    if (m.scoreAfter === null) pen = false;
    else {
      path += `${pen ? "L" : "M"}${m.number} ${(-Math.max(-top, Math.min(top, m.scoreAfter))).toFixed(1)}`;
      pen = true;
    }
  }
  return { path, top };
}
export const leadText = (score: number) => (lead(score) === "Even" ? "even" : `${score > 0 ? "Black" : "White"} leads by ${Math.abs(score).toFixed(1)}`);

/** The whole game as one line, with its phases and its costly moves. Pointing at it reads a move; a click opens it. */
export function Turns({ line, review, side, onGoto }: { line: MoveItem[]; review: Review; /** Whose costly moves are marked, or everybody's. */ side?: Color | null; onGoto: (move: number) => void }) {
  const [at, setAt] = useState<number | null>(null);
  const { path, top } = useMemo(() => scoreLine(line), [line]);
  const count = Math.max(1, line.length);
  const marks = line.filter((m) => (!side || m.color === side) && (m.verdict === "mistake" || m.verdict === "blunder" || (m.verdict === "best" && m.key)));
  const say = (n: number | null) => {
    const m = n ? line[n - 1] : undefined;
    return m ? `Move ${m.number} · ${m.point} · ${m.scoreAfter === null ? "not analysed yet" : leadText(m.scoreAfter)}` : null;
  };
  const move = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    return Math.min(line.length, Math.max(1, Math.round(((e.clientX - box.left) / box.width) * count)));
  };
  const key = (e: KeyboardEvent) => {
    const now = at ?? 0;
    const next = { ArrowLeft: now - 1, ArrowRight: now + 1, PageUp: now - 10, PageDown: now + 10, Home: 1, End: line.length }[e.key];
    if (next !== undefined) {
      e.preventDefault();
      setAt(Math.min(line.length, Math.max(1, next)));
    } else if (e.key === "Enter" && at) onGoto(at);
  };
  return (
    <section className="go-note" aria-label="Where the game turned">
      <div className="go-note-head view-turns-head">
        <h2 className="view-plain-title go-spacer">Where the game turned</h2>
        <span className="go-caption go-dim go-num">{say(at) ?? "Above the line Black leads, below White leads"}</span>
      </div>
      <div
        className="view-turns" tabIndex={0} role="slider" aria-label="Score by move. Press Enter to open the move on the board" aria-valuemin={0} aria-valuemax={line.length} aria-valuenow={at ?? 0} aria-valuetext={say(at) ?? "No move chosen"}
        onPointerMove={(e) => setAt(move(e))} onPointerLeave={() => setAt(null)} onClick={(e) => onGoto(move(e as unknown as PointerEvent<HTMLDivElement>))} onKeyDown={key}
      >
        <svg className="go-graph" viewBox={`0 ${-top * 1.05} ${count} ${top * 2.3}`} preserveAspectRatio="none" aria-hidden="true">
          {review.phases.slice(1).map((p) => <path key={p.phase} className="view-turns-phase" d={`M${p.from} ${-top * 1.05}V${top * 1.25}`} />)}
          <path className="go-graph-zero" d={`M0 0H${count}`} />
          <path className="go-graph-line" d={path} />
          {marks.map((m) => <path key={m.node} className={`view-mark view-mark-${m.verdict}`} d={`M${m.number} ${top * 1.12}V${top * 1.24}`} />)}
          {at && <path className="go-graph-now" d={`M${at} ${-top * 1.05}V${top * 1.25}`} />}
        </svg>
        <span className="view-scale go-caption" aria-hidden="true">B+{Math.round(top)}</span>
        <span className="view-scale view-scale-low go-caption" aria-hidden="true">W+{Math.round(top)}</span>
      </div>
      <div className="view-phases">
        {review.phases.map((p, i) => (
          <span key={p.phase} style={{ flexGrow: Math.max(1, p.to - p.from + 1) }}>
            <b>{phaseName(p.phase)}</b>
            <span className="go-dim">{i ? `from move ${p.from}` : `to move ${p.to}`}</span>
            <span className="go-dim">{lostText(p.lost, review.analysed < review.total)}</span>
          </span>
        ))}
      </div>
    </section>
  );
}
export const pointsText = (n: number) => {
  const v = n < 10 ? Number(n.toFixed(1)) : Math.round(n);
  return `${v} ${v === 1 ? "point" : "points"}`;
};
const lostText = (n: number, running: boolean) => (n >= 0.05 ? `${pointsText(n)} lost${running ? " so far" : ""}` : running ? "still checking" : "nothing lost");
