// When a replay goes on. Kept apart from the view so that it can be tested without a window.
import type { MoveItem } from "./types";

/** A move whose check takes longer than this is not waited for. */
export const LONGEST_CHECK = 12_000;

export interface ReplayState {
  /** The move on the board; none at the start of the game. */
  here: MoveItem | undefined;
  /** The replay brought us here. The move it was started on never stops it. */
  arrived: boolean;
  atEnd: boolean;
  stopAtKeyMoves: boolean;
  /** The engine can tell which moves are key moves. */
  canCheck: boolean;
  seconds: number;
  /** For how long this move has been on the board, in milliseconds. */
  shownFor: number;
}

/** "stop", or the milliseconds until the next move. Asked again whenever something is learned about the move. */
export function replayStep({ here, arrived, atEnd, stopAtKeyMoves, canCheck, seconds, shownFor }: ReplayState): "stop" | number {
  const stops = arrived && stopAtKeyMoves;
  if (atEnd || (stops && here?.key)) return "stop";
  const unknown = stops && canCheck && here !== undefined && here.verdict === null;
  return Math.max(0, (unknown ? Math.max(seconds * 1000, LONGEST_CHECK) : seconds * 1000) - shownFor);
}
