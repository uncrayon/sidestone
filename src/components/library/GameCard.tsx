import { memo } from "react";
import { rankText, resultText } from "../../lib/board";
import type { LibraryGame } from "../../lib/types";
import { Icon } from "../Icon";
import { dateText, plural, sizeText } from "../settings/format";
import { BoardThumb } from "./BoardThumb";

/** "You vs Sidestone 10k". Names in records are long, so their ranks are in the tooltip. */
export function gameTitle({ info, shelf }: LibraryGame): string {
  const who = (name: string, rank: string, color: string) => [name || color, shelf === "local" && name && name !== "You" && rank.length <= 4 ? rank : ""].filter(Boolean).join(" ");
  return `${who(info.black, info.blackRank, "Black")} vs ${who(info.white, info.whiteRank, "White")}`;
}
/** A game against the engine that can still be played on. */
export const unfinished = ({ shelf, info }: LibraryGame) => shelf === "local" && !info.result && [info.black, info.white].sort().join() === "Sidestone,You";
const outcome = (g: LibraryGame) => resultText(g.info.result) || (unfinished(g) ? "not finished" : g.shelf === "local" && !g.info.result ? "no result" : "");

interface Props {
  game: LibraryGame;
  /** Null outside of selecting. */
  selected: boolean | null;
  onOpen: (g: LibraryGame) => void;
  onDelete: (g: LibraryGame) => void;
  onSelect: (g: LibraryGame) => void;
}
export const GameCard = memo(function GameCard({ game, selected, onOpen, onDelete, onSelect }: Props) {
  const { info } = game;
  const title = gameTitle(game);
  const when = [dateText(info.date), outcome(game)].filter(Boolean).join(" · ") || "No date";
  const what = [plural(game.moves, "move"), sizeText(info.size), info.handicap > 1 && `${info.handicap} handicap stones`].filter(Boolean).join(" · ");
  const more = [title, when, what, info.event, info.place, info.blackRank && `Black ${rankText(info.blackRank)}`, info.whiteRank && `White ${rankText(info.whiteRank)}`].filter(Boolean).join("\n");
  return (
    <>
      <button type="button" className="go-game view-card" title={more} aria-pressed={selected ?? undefined} onClick={() => (selected === null ? onOpen(game) : onSelect(game))}>
        <BoardThumb board={game.thumb} size={info.size} />
        <span className="view-card-text">
          <b className="go-ellipsis">{title}</b>
          <span className="go-caption go-dim go-ellipsis">{when}</span>
          <span className="go-caption go-dim go-ellipsis">{what}</span>
          {game.analysed && <span className="go-verdict go-verdict-good view-card-chip"><Icon name="check" />Checked</span>}
        </span>
        {selected !== null && <span className="view-card-tick">{selected && <Icon name="check" />}</span>}
      </button>
      {selected === null && (
        <button type="button" className="go-btn go-btn-icon go-btn-small view-card-delete" aria-label={`Delete ${title}`} title="Delete" onClick={() => onDelete(game)}>
          <Icon name="trash" />
        </button>
      )}
    </>
  );
});
