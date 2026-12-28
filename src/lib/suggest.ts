import type { GameView } from "./types";
import { isLive } from "./board";

/** Two questions that fit the position, so that asking is one click. */
export function suggestions(view: GameView): string[] {
  const { facts } = view;
  const out: string[] = [];
  const last = view.line[view.moveNumber - 1];
  const mine = view.you;
  if (last && (last.verdict === "mistake" || last.verdict === "blunder")) out.push(last.color === mine ? "Why was that move bad?" : "Why does that move lose points?");
  if (facts?.groups.some((g) => (g.status === "atari" || g.status === "weak") && (mine === null || g.color === mine))) out.push(mine === null ? "Can those stones be saved?" : "Can I still save them?");
  // The first thing to ask about a game that is over is the game, not one position.
  if (view.ended && view.kind === "play") out.push("Where did the game turn?", "What should I practise?");
  if (facts?.phase === "endgame") out.push("What does sente mean?", "Count the score with me");
  if (facts?.phase === "opening") out.push("Where are the big points?", "What is this opening about?");
  if (!isLive(view)) out.push("Which group is weakest?", "Explain the last 10 moves");
  out.push("Who is ahead, and why?", "Which groups are weak?");
  return out.slice(0, 2);
}
