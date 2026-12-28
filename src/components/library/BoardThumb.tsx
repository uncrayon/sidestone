import { memo } from "react";

const R = 0.475;
const dot = (x: number, y: number, r: number) => `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;

const grids = new Map<number, { lines: string; stars: string }>();
function grid(size: number) {
  let g = grids.get(size);
  if (!g) {
    const end = size - 1;
    const low = size >= 13 ? 3 : 2;
    const at = size < 7 ? [] : [low, ...(size % 2 ? [end / 2] : []), end - low];
    let lines = "";
    for (let i = 0; i < size; i++) lines += `M0 ${i}H${end}M${i} 0V${end}`;
    // A 9×9 board has its four corners and the middle.
    const stars = at.flatMap((x) => at.filter((y) => size >= 13 || (x === end / 2) === (y === end / 2)).map((y) => dot(x, y, 0.1))).join("");
    grids.set(size, (g = { lines, stars }));
  }
  return g;
}

/** A small, still board. All stones of a colour are one path, so a page of them stays light. */
export const BoardThumb = memo(function BoardThumb({ board, size, label, last }: { board: string; size: number; /** Left out where the text beside it says the same. */ label?: string; /** Column and row of the stone to mark. */ last?: { x: number; y: number } | null }) {
  const { lines, stars } = grid(size);
  let black = "";
  let white = "";
  for (let i = 0; i < board.length; i++) {
    if (board[i] === "X") black += dot(i % size, Math.floor(i / size), R);
    else if (board[i] === "O") white += dot(i % size, Math.floor(i / size), R);
  }
  const under = last && board[last.y * size + last.x];
  return (
    <svg className="go-board" viewBox={`-0.6 -0.6 ${size + 0.2} ${size + 0.2}`} role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      <path className="go-line" d={lines} />
      <path className="go-star" d={stars} />
      <path className="go-b" d={black} />
      <path className="go-w" d={white} />
      {last && (under === "X" || under === "O") && <circle className={`go-last ${under === "X" ? "go-last-on-b" : "go-last-on-w"}`} cx={last.x} cy={last.y} r={0.24} />}
    </svg>
  );
});
