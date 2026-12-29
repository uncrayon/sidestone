import type { EngineStatus } from "./types";

/** What is missing when the engine runs but nothing can judge a move, as right after the first start of an app with KataGo inside. */
export const noVerdicts = (engine: EngineStatus | null): string | null =>
  engine?.state === "ready" && engine.checkedAvailable === false && !engine.message ? "Moves are not judged yet: that needs the strong network" : null;
