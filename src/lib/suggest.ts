import type { CoachMode, Color, GameView, GroupFact } from "./types";
import { colorName, isLive } from "./board";

export function groupTitle(g: GroupFact, you: Color | null): string {
  const whose = g.color === you ? "Your" : `${colorName(g.color)}'s`;
  return `${whose} ${g.stones.length === 1 ? "stone" : "group"} at ${g.stones[0]} ${g.status === "atari" ? "is in atari" : "is weak"}`;
}

/** The facts name the colours. To the person who plays one of them it is "you". */
export function yours(text: string, you: Color | null): string {
  if (!you) return text;
  const start = (at: number) => at === 0 || /[.!?]\s*$/.test(text.slice(0, at));
  return text
    .replace(new RegExp(`\\b${colorName(you)}('s| can)\\b`, "g"), (_, what: string, at: number) => (what === "'s" ? (start(at) ? "Your" : "your") : start(at) ? "You can" : "you can"));
}

/** Two questions that fit the position, so that asking is one click. */
export function suggestions(view: GameView, coach?: CoachMode): string[] {
  const { facts } = view;
  const out: string[] = [];
  // In a quiet game a question must not say what the coach keeps to itself.
  const quiet = isLive(view) && coach === "quiet";
  const last = view.line[view.moveNumber - 1];
  const mine = view.you;
  if (!quiet && last && (last.verdict === "mistake" || last.verdict === "blunder")) out.push(last.color === mine ? "Why was that move bad?" : "Why does that move lose points?");
  const danger = quiet ? undefined : facts?.groups.find((g) => (g.status === "atari" || g.status === "weak") && (mine === null || g.color === mine));
  if (danger) out.push(mine === null ? `Can the ${danger.stones.length === 1 ? "stone" : "group"} at ${danger.stones[0]} be saved?` : `Can I still save ${danger.stones[0]}?`);
  // The first thing to ask about a game that is over is the game, not one position.
  if (view.ended && view.kind === "play") out.push("Where did the game turn?", view.twoPeople ? "What should each side practise?" : "What should I practise?");
  if (facts?.phase === "endgame") out.push("What does sente mean?", "Count the score with me");
  if (facts?.phase === "opening") out.push("Where are the big points?", "What is this opening about?");
  if (!isLive(view)) out.push("Which group is weakest?", "Explain the last 10 moves");
  out.push("Who is ahead, and why?", "Which groups are weak?");
  return out.slice(0, 2);
}
