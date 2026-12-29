import type { GameView } from "./types";

const points = (n: number) => `${Math.round(n)} ${Math.round(n) === 1 ? "point" : "points"}`;

/** What to do, and then how it went, for a move from the review that is tried again. Judged by the engine only. */
export function tryText(trying: { number: number; point: string; loss: number | null }, view: GameView, canCheck: boolean): string {
  const { number, point, loss } = trying;
  const old = point === "pass" ? "The pass" : point;
  const move = view.variation ? view.line[number - 1] : undefined;
  if (!move) return `Find a better move than ${point === "pass" ? "the pass" : point}, and play it on the board. ${loss && loss >= 1 ? `${old} cost about ${points(loss)}.` : ""}`.trim();
  const name = move.point === "pass" ? "The pass" : move.point;
  if (move.verdict === null) return canCheck ? `Checking ${move.point === "pass" ? "the pass" : move.point} with KataGo…` : `The strong network is needed to say how good ${move.point === "pass" ? "the pass" : move.point} is.`;
  if (move.verdict === "best" || move.verdict === "good") return `Well found. ${name} is a good move here.`;
  const cost = `${name} costs about ${points(move.loss ?? 0)}`;
  // Two checks of the same position differ by a point or so.
  return loss !== null && move.loss !== null && move.loss < loss - 1.5 ? `${cost}. That is better than ${old === "The pass" ? "the pass" : old}, but there is still more.` : `${cost}, so it is no better. Try another one.`;
}
