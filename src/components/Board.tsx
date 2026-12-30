import { memo, useId, useMemo, useState, type KeyboardEvent, type PointerEvent } from "react";
import { colorName, columns, place, toPoint, toXY, type Stones } from "../lib/board";
import type { Area, Color, GroupFact } from "../lib/types";

export interface BoardProps {
  board: Stones;
  size: number;
  /** What the board shows, in words. */
  label: string;
  className?: string;
  lastMove?: string | null;
  coordinates?: boolean;
  /** +1 Black to -1 White for every point. */
  ownership?: number[] | null;
  areas?: Area[];
  danger?: GroupFact[];
  /** Points with a number, best first. */
  ideas?: { point: string; label: string }[];
  /** Move numbers to write on the stones. */
  numbers?: Map<string, number> | null;
  /** A stone that lost points. */
  mistakes?: string[];
  /** A point the text talks about. */
  spot?: string | null;
  koPoint?: string | null;
  toPlay?: Color;
  /** Stones can be placed by click or with the keyboard. */
  onPlay?: (point: string) => void;
  /** When stones can be placed again, for a screen reader. Without it: when it is the person's turn. */
  waits?: string;
  /** The arrow keys move a cursor. Stays on while the opponent thinks, so that the keyboard keeps its place. */
  keyboard?: boolean;
  /** A stone of the other side that lost points: a chance, not a fault of yours. */
  chance?: string | null;
}

const STARS: Record<number, number[]> = { 19: [3, 9, 15], 13: [3, 6, 9], 9: [2, 4, 6] };
const range = (n: number) => Array.from({ length: n }, (_, i) => i);

/** The empty board: never changes while a game is open. */
const Grid = memo(function Grid({ size, coordinates }: { size: number; coordinates: boolean }) {
  const end = size - 1;
  const stars = STARS[size] ?? [];
  // About the same size on the screen whatever the board, with room to grow on a small one.
  const style = { fontSize: `${Math.max(0.2, 0.34 * Math.min(1, (size + 6) / 25))}px` };
  return (
    <g>
      <path className="go-line" d={range(size).map((i) => `M0 ${i}H${end}M${i} 0V${end}`).join("")} />
      {stars.flatMap((x) => stars.filter((y) => size !== 9 || (x === 4) === (y === 4)).map((y) => <circle key={`${x}-${y}`} className="go-star" cx={x} cy={y} r="0.1" />))}
      {coordinates &&
        columns(size).map((letter, i) => (
          <g key={letter} aria-hidden="true">
            <text className="go-coord" style={style} x={i} y={-0.6}>{letter}</text>
            <text className="go-coord" style={style} x={i} y={end + 0.83}>{letter}</text>
            <text className="go-coord" style={style} x={-0.72} y={i + 0.12}>{size - i}</text>
            <text className="go-coord" style={style} x={end + 0.72} y={i + 0.12}>{size - i}</text>
          </g>
        ))}
    </g>
  );
});

const Stone = memo(function Stone({ x, y, black }: { x: number; y: number; black: boolean }) {
  return <circle className={black ? "go-b" : "go-w"} cx={x} cy={y} r="0.475" />;
});

/** Squares grow with certainty. Points that could still go either way get none. */
const Territory = memo(function Territory({ ownership, board, size }: { ownership: number[]; board: Stones; size: number }) {
  return (
    <g>
      {ownership.map((own, i) => {
        const sure = Math.abs(own);
        const stone = own > 0 ? "X" : "O";
        if (sure < 0.45 || board[i] === stone) return null;
        const r = 0.12 + (0.2 * (sure - 0.45)) / 0.55;
        return <rect key={i} className={own > 0 ? "go-terr-b" : "go-terr-w"} x={(i % size) - r} y={Math.floor(i / size) - r} width={2 * r} height={2 * r} rx="0.04" />;
      })}
    </g>
  );
});

function Badge({ x, y, text, r, className }: { x: number; y: number; text: string; r: number; className: string }) {
  return (
    <g>
      <circle className={className} cx={x} cy={y} r={r} />
      <text className="go-mark-text" x={x} y={y + 0.16}>{text}</text>
    </g>
  );
}

export function Board(p: BoardProps) {
  const { board, size, coordinates = true, onPlay, toPlay = "black" } = p;
  const margin = coordinates ? 0.95 : 0.6;
  const span = size - 1 + 2 * margin;
  const [hover, setHover] = useState<string | null>(null);
  const [cursor, setCursor] = useState<{ x: number; y: number } | null>(null);
  const help = useId();

  const open = (point: string) => point !== p.koPoint && place(board, size, toPlay, point) !== null;
  const ghost = onPlay && hover && open(hover) ? toXY(hover, size) : null;
  const last = p.lastMove ? toXY(p.lastMove, size) : null;
  const stoneAt = (at: { x: number; y: number }) => board[at.y * size + at.x];

  const pointAt = (e: PointerEvent<SVGSVGElement>): string | null => {
    const box = e.currentTarget.getBoundingClientRect();
    const x = Math.round(((e.clientX - box.left) / box.width) * span - margin);
    const y = Math.round(((e.clientY - box.top) / box.height) * span - margin);
    return x < 0 || y < 0 || x >= size || y >= size ? null : toPoint(x, y, size);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (!cursor || e.ctrlKey || e.metaKey || e.altKey) return;
    const move = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    const clamp = (v: number) => Math.max(0, Math.min(size - 1, v));
    if (move) setCursor({ x: clamp(cursor.x + move[0]), y: clamp(cursor.y + move[1]) });
    else if (e.key === "Enter") onPlay?.(toPoint(cursor.x, cursor.y, size));
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const marks = useMemo(() => new Set(p.numbers?.keys()), [p.numbers]);

  return (
    <div
      className={`board ${p.className ?? ""}`}
      {...(p.keyboard && {
        role: "application", tabIndex: 0, "aria-label": p.label, "aria-describedby": help, onKeyDown,
        // The cursor is for the keyboard. After a click the arrow keys keep stepping through the game.
        onFocus: (e) => e.target.matches(":focus-visible") && setCursor((c) => c ?? last ?? { x: (size - 1) / 2, y: (size - 1) / 2 }),
        onBlur: () => setCursor(null),
        onMouseDown: (e) => e.preventDefault(),
      })}
    >
      <svg
        className="go-board" viewBox={`${-margin} ${-margin} ${span} ${span}`} role="img" aria-label={p.label} data-playable={onPlay ? "" : undefined}
        onPointerMove={onPlay && ((e) => setHover(pointAt(e)))}
        onPointerLeave={() => setHover(null)}
        onClick={onPlay && ((e) => {
          const point = pointAt(e as unknown as PointerEvent<SVGSVGElement>);
          if (point && open(point)) onPlay(point);
          else if (point === p.koPoint && point) onPlay(point);
        })}
      >
        <Grid size={size} coordinates={coordinates} />
        {[...board].map((c, i) => c !== "." && <Stone key={i} x={i % size} y={Math.floor(i / size)} black={c === "X"} />)}
        {p.ownership && p.ownership.length === board.length && <Territory ownership={p.ownership} board={board} size={size} />}
        {p.numbers &&
          [...p.numbers].map(([point, n]) => {
            const at = toXY(point, size);
            const stone = at && stoneAt(at);
            if (!at || stone === ".") return null;
            return <text key={point} className={stone === "X" ? "go-num-on-b" : "go-num-on-w"} style={n > 99 ? { fontSize: "0.36px" } : undefined} x={at.x} y={at.y + 0.15}>{n}</text>;
          })}
        {last && stoneAt(last) !== "." && (
          <circle className={`go-last go-last-on-${stoneAt(last) === "X" ? "b" : "w"}`} cx={last.x} cy={last.y} r={marks.has(p.lastMove!) ? 0.39 : 0.24} />
        )}
        {p.koPoint && toXY(p.koPoint, size) && <rect className="ko-mark" x={toXY(p.koPoint, size)!.x - 0.2} y={toXY(p.koPoint, size)!.y - 0.2} width="0.4" height="0.4" />}
        {p.danger?.flatMap((g) =>
          g.stones.map((s) => {
            const at = toXY(s, size);
            return at && <circle key={`d${s}`} className="go-ring-danger" data-status={g.status} cx={at.x} cy={at.y} r="0.44" />;
          }),
        )}
        {p.areas?.map((a) => {
          const at = toXY(a.center, size);
          if (!at) return null;
          // The letter sits on the ring, turned inwards where it would leave the board.
          const d = a.radius * 0.72;
          const x = at.x + d > size - 0.6 ? at.x - d : at.x + d;
          const y = at.y - d < -0.4 ? at.y + d : at.y - d;
          return (
            <g key={a.label}>
              <circle className="go-ring-opportunity" cx={at.x} cy={at.y} r={a.radius} />
              <Badge className="area-letter" x={x} y={y} r={0.4} text={a.label} />
            </g>
          );
        })}
        {p.ideas?.map((idea) => {
          const at = toXY(idea.point, size);
          return at && stoneAt(at) === "." && <Badge key={idea.point} className="go-idea" x={at.x} y={at.y} r={0.42} text={idea.label} />;
        })}
        {p.chance && toXY(p.chance, size) && <circle className="chance-ring" cx={toXY(p.chance, size)!.x} cy={toXY(p.chance, size)!.y} r="0.53"><title>This move lost points. It may be your chance.</title></circle>}
        {p.mistakes?.map((point) => {
          const at = toXY(point, size);
          return at && (
            <g key={point} className="mistake-badge">
              <Badge className="go-badge-disc" x={at.x + 0.38} y={at.y - 0.38} r={0.28} text="!" />
            </g>
          );
        })}
        {p.spot && toXY(p.spot, size) && <circle className="spot-ring" cx={toXY(p.spot, size)!.x} cy={toXY(p.spot, size)!.y} r="0.56" />}
        {ghost && <g className="go-ghost"><Stone x={ghost.x} y={ghost.y} black={toPlay === "black"} /></g>}
        {cursor && (
          <g className="cursor">
            <rect x={cursor.x - 0.52} y={cursor.y - 0.52} width="1.04" height="1.04" rx="0.12" />
            <rect x={cursor.x - 0.52} y={cursor.y - 0.52} width="1.04" height="1.04" rx="0.12" />
          </g>
        )}
      </svg>
      {p.keyboard && (
        <>
          <span id={help} className="sr-only">Arrow keys move the cursor. Enter plays there{onPlay ? "" : ` ${p.waits ?? "when it is your turn"}`}.</span>
          <span className="sr-only" role="status">
            {cursor && `${toPoint(cursor.x, cursor.y, size)}, ${{ X: "black stone", O: "white stone" }[stoneAt(cursor)] ?? (open(toPoint(cursor.x, cursor.y, size)) ? "empty" : `not free for ${colorName(toPlay)}`)}`}
          </span>
        </>
      )}
    </div>
  );
}
