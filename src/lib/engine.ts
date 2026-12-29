import type { EngineStatus } from "./types";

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
