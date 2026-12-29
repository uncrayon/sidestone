import { useMemo, type PointerEvent } from "react";
import { lead } from "../lib/board";
import { gotoMove } from "../lib/store";
import type { GameView } from "../lib/types";

const LIMIT = 20;

/** The score after every move. Above the line Black leads, below it White. Click to go to a move. */
export function ScoreGraph({ view, height }: { view: GameView; height: number }) {
  const { line, moveNumber } = view;
  // A game still being played needs room to grow, or the first moves would fill the whole width.
  const width = Math.max(1, view.ended ? line.length : Math.max(line.length, Math.round(view.info.size ** 2 * 0.7)));
  const { path, marks, scale } = useMemo(() => {
    const scores = line.map((m) => m.scoreAfter);
    const scale = Math.max(LIMIT, ...scores.filter((s) => s !== null).map((s) => Math.min(60, Math.abs(s))));
    let d = "";
    let pen = false;
    for (const m of line) {
      if (m.scoreAfter === null) pen = false;
      else {
        // A score beyond the scale stays in sight at its edge.
        d += `${pen ? "L" : "M"}${m.number} ${Math.max(-scale, Math.min(scale, -m.scoreAfter)).toFixed(1)}`;
        pen = true;
      }
    }
    return { path: d, scale, marks: line.filter((m) => m.verdict === "mistake" || m.verdict === "blunder" || (m.verdict === "best" && m.key)) };
  }, [line]);
  const at = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    return Math.min(line.length, Math.max(0, Math.round(((e.clientX - box.left) / box.width) * width)));
  };
  const score = line[moveNumber - 1]?.scoreAfter;
  return (
    <div
      className="graph" style={{ height }} role="slider" tabIndex={0} aria-label="Score by move" aria-valuemin={0} aria-valuemax={line.length} aria-valuenow={moveNumber}
      aria-valuetext={`Move ${moveNumber}${score == null ? "" : `, ${lead(score)}`}`}
      onPointerDown={(e) => { e.preventDefault(); e.currentTarget.setPointerCapture(e.pointerId); gotoMove(at(e)); }}
      onPointerMove={(e) => e.buttons === 1 && gotoMove(at(e))}
    >
      <svg className="go-graph" viewBox={`0 ${-scale - 2} ${width} ${2 * scale + 4}`} preserveAspectRatio="none" aria-hidden="true">
        <path className="go-graph-zero" d={`M0 0H${width}`} />
        <path className="go-graph-line" d={path} />
        {marks.map((m) => <path key={m.node} d={`M${m.number} ${scale * 0.9}V${scale + 2}`} stroke={`var(--verdict-${m.verdict})`} strokeWidth="3" vectorEffect="non-scaling-stroke" />)}
        <path className="go-graph-now" d={`M${moveNumber} ${-scale - 2}V${scale + 2}`} />
      </svg>
    </div>
  );
}
