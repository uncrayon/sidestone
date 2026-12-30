import type { EngineStatus, Judging } from "./types";

/** Whether the opponent called "max" has only the small network to play with. */
const quickOnly = (engine: EngineStatus | null) => engine?.checkedAvailable === false;

/** The name of that opponent in the list of a new game. */
export const maxName = (engine: EngineStatus | null) => (quickOnly(engine) ? "Quick network" : "Full strength");

/** What a new game says about the opponent that is chosen. */
export function opponentSays(rank: string, engine: EngineStatus | null): string {
  const noRanks = engine?.humanAvailable === false;
  if (rank !== "max") return noRanks ? "For play at this rank, get the human-like network in Settings" : "Plays like people of this rank do, mistakes included";
  if (quickOnly(engine)) return `The engine with its small, rough network. For full strength${noRanks ? " or a rank" : ""}, get the ${noRanks ? "other networks" : "strong network"} in Settings`;
  return `The engine at full strength${noRanks ? ". For a rank, get the human-like network in Settings" : ""}`;
}

/** The opponent of the open game, whose view says "full strength" whatever network there is. */
export const opponentName = (opponent: string | null, engine: EngineStatus | null) => (opponent === "full strength" && quickOnly(engine) ? "quick network" : opponent);

/** What is missing when the engine runs but nothing can judge a move, as right after the first start of an app with KataGo inside. */
export const noVerdicts = (engine: EngineStatus | null): string | null =>
  engine?.state === "ready" && engine.checkedAvailable === false && !engine.message ? "Moves are not judged yet: that needs the strong network" : null;

/** Whether a check of a move can still come. Not when the strong network is missing or has failed. */
export const canCheck = (engine: EngineStatus | null) => engine?.checkedAvailable !== false && engine?.state !== "failed" && engine?.state !== "missing";

/** What a game of two people has to do without for now. They can play all the same. */
export function goesWithout(engine: EngineStatus | null): string | null {
  switch (engine?.state) {
    case "missing": return "The engine is not installed. You can play without it, but there will be no score, no territory and no notes on mistakes, and hints see only stones in atari. Add it in Settings at any time, also during the game.";
    case "failed": return "The engine does not run. You can play without it, but until it runs again there will be no score, no territory and no notes on mistakes, and hints see only stones in atari. Settings say what is wrong.";
    case "starting": case "tuning": return "The engine is still getting ready. You can start now: the score and the notes on mistakes come as soon as it runs.";
  }
  return engine?.checkedAvailable === false ? "The score and the territory will be there, but no notes on mistakes: those need the strong network. Add it in Settings at any time." : null;
}

/** What a review says about the moves that only had a short look. */
export const shortLooks = (n: number, able: boolean) =>
  `${n} ${n === 1 ? "move" : "moves"} got a short look only, because the light way is in use. It can miss a mistake, also a large one.${able ? " Go to a move to have it checked in full." : ""}`;

/** From this many visits on there is something to save. As LEAST_VISITS in crates/engine/src/host.rs. */
const LEAST_VISITS = 10;

const secondsText = (s: number) => (s < 1 ? "less than a second" : Math.round(s) === 1 ? "about 1 second" : `about ${Math.round(s)} seconds`);

/** Which way of checking is in use, and why. */
export function judgingSays(chosen: Judging, visits: number, engine: EngineStatus | null): string {
  const now = engine?.judging;
  const takes = now?.seconds == null ? null : `A check takes ${secondsText(now.seconds)} on this computer`;
  if (chosen !== "thorough" && visits < LEAST_VISITS) return "Thorough. With so few visits a shorter look first saves nothing";
  if (chosen === "automatic" && !takes && !now?.light) return "Thorough, until it is known how long a check takes on this computer";
  const why = takes ?? "Checks were slow on this computer";
  if (chosen === "light" || (chosen === "automatic" && now?.light)) return `Light.${chosen === "light" && !takes ? "" : ` ${why}.`} Moves get a short look first, and possible mistakes the full one`;
  return `Thorough.${takes ? ` ${takes}.` : ""} Every move gets the full look`;
}
