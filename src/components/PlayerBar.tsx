import type { ReactNode } from "react";
import { colorName, isLive, mayPlay, rankText } from "../lib/board";
import { opponentName } from "../lib/engine";
import { FAR, hint, mainLine, pass, retryOpponent, set, step, undo, useStore } from "../lib/store";
import type { Color, GameView } from "../lib/types";
import { Icon } from "./Icon";

/** Why the opponent does not move. On a line of its own, so that all of it can be read. */
export function Problem({ view }: { view: GameView }) {
  if (!view.problem || view.ended) return null;
  return <div className="stage-line problem" role="alert"><Icon name="alert" /><span title={view.problem}>{view.problem}</span><button className="go-btn go-btn-small" onClick={retryOpponent}>Try again</button></div>;
}

export function PlayerBar({ view, color, children }: { view: GameView; color: Color; children?: ReactNode }) {
  const { info } = view;
  const name = color === "black" ? info.black : info.white;
  const rank = color === "black" ? info.blackRank : info.whiteRank;
  const opponent = useStore((s) => opponentName(view.opponent, s.engine));
  const theirs = view.kind === "play" && view.you !== null && color !== view.you;
  const turn = !view.ended && view.toPlay === color;
  const captured = <span className="go-caption go-dim go-num captured">{view.captures[color]} captured</span>;
  return (
    <div className="go-player" data-turn={turn}>
      <i className={`go-stone go-stone-${color === "black" ? "b" : "w"} big`} title={color === "black" ? "Black" : "White"} />
      <b className="go-ellipsis">{name || (color === "black" ? "Black" : "White")}</b>
      <span className="go-dim go-ellipsis">{(theirs && opponent) || rankText(rank)}</span>

      <span className="go-turn">{theirs && view.thinking ? "Thinking" : "To play"}</span>
      {children ? <>{captured}<span className="go-spacer" />{children}</> : <><span className="go-spacer" />{captured}</>}
    </div>
  );
}

/** What you can do in a game that is still going on. */
export function PlayActions({ view, territory }: { view: GameView; territory: boolean }) {
  const busy = useStore((s) => s.hintBusy);
  const hinted = useStore((s) => s.hint?.step);
  const mine = mayPlay(view);
  // Of two people these buttons serve the one whose turn it is.
  const by = view.twoPeople ? ` for ${colorName(view.toPlay)}` : "";
  if (view.variation || view.moveNumber < view.lineLength) {
    return (
      <span className="actions">
        <span className="go-dim go-num">Move {view.moveNumber} of {view.lineLength}</span>
        <button className="go-btn" onClick={async () => { if (view.variation) await mainLine(); await step(FAR); }}><Icon name="next" />Back to the game</button>
      </span>
    );
  }
  return (
    <span className="actions">
      <button className="go-btn go-btn-flat" title="Territory (T)" aria-pressed={territory} onClick={() => set({ territory: !territory })}><Icon name="layers" /><span className="wide">Territory</span></button>
      <button className="go-btn go-btn-flat" title="Hint (H)" disabled={busy || !mine || hinted === "move"} onClick={() => hint()}><Icon name="bulb" />Hint</button>
      <button className="go-btn go-btn-flat" title={by ? `Pass${by}` : "Pass your turn"} disabled={!mine} onClick={() => void pass()} onKeyDown={(e) => { if (view.twoPeople && e.repeat) e.preventDefault(); }}><Icon name="skip" />Pass</button>
      <button className="go-btn go-btn-flat go-btn-icon" aria-label={by ? "Take back the last move" : "Take back"} title={by ? "Take back the last move" : "Take back"} disabled={view.moveNumber === 0} onClick={() => undo()}><Icon name="undo" /></button>
      <button className="go-btn go-btn-flat go-btn-icon" aria-label={`Resign${by}`} title={`Resign${by}`} disabled={!isLive(view)} onClick={() => set({ dialog: "resign" })}><Icon name="flag" /></button>
    </span>
  );
}
