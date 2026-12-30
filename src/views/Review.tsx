import { useEffect, useRef, useState } from "react";
import { api, errorText } from "../lib/backend";
import { colorName, isLive, rankText, toXY } from "../lib/board";
import { canCheck, noVerdicts, shortLooks } from "../lib/engine";
import { parseRich } from "../lib/rich";
import { set, toast, useStore } from "../lib/store";
import type { Color, GameView, MoveItem, Review as Findings } from "../lib/types";
import { Icon } from "../components/Icon";
import { VerdictChip } from "../components/MoveNote";
import { phaseName } from "../components/PositionPanel";
import { BoardThumb } from "../components/library/BoardThumb";
import { pointsText, Turns } from "../components/library/Turns";
import { plural, sizeText } from "../components/settings/format";
import { useEscape } from "../components/settings/parts";
import "./views.css";

const NUMBERS = ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"];

/** Reads the review again as the analysis goes on: at most one request at a time, and never an older answer over a newer one. */
function useReview(game: GameView | null, side: Color | null) {
  // With the side it was made for: until the other one is here, the numbers on the page belong together.
  const [found, setFound] = useState<{ review: Findings; side: Color | null } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tries, setTries] = useState(0);
  const busy = useRef(false);
  const again = useRef(false);
  const id = game?.id;
  useEffect(() => {
    if (!id) return;
    let gone = false;
    let timer = 0;
    const read = async () => {
      if (busy.current) return void (again.current = true);
      busy.current = true;
      try {
        const next = await api.gameReview(side);
        if (!gone) {
          setFound({ review: next, side });
          setError(null);
        }
      } catch (e) {
        if (!gone) setError(errorText(e));
      }
      busy.current = false;
      if (again.current) {
        again.current = false;
        if (!gone) timer = window.setTimeout(() => void read(), 400);
      }
    };
    void read();
    return () => {
      gone = true;
      clearTimeout(timer);
      // The next run of this effect asks for itself.
      busy.current = false;
      again.current = false;
    };
  }, [id, game, side, tries]);
  return { review: found?.review ?? null, side: found?.side ?? null, error, retry: () => setTries((t) => t + 1) };
}

/** Text of a note. Points are only set off here: the board they belong to is one click away. */
function NoteText({ text }: { text: string }) {
  return parseRich(text).map((p, i) => (
    <p key={i}>{p.map((x, j) => (x.kind === "point" ? <b key={j} className="go-num">{x.point}</b> : x.kind === "bold" ? <b key={j}>{x.text}</b> : x.kind === "text" ? x.text : null))}</p>
  ));
}

function subtitle({ info, you, lineLength }: GameView): string {
  const name = (who: string, rank: string, color: string) => [who || color, rank && rankText(rank)].filter(Boolean).join(" ");
  const sides = you === "black" ? `You played Black against ${name(info.white, info.whiteRank, "White")}`
    : you === "white" ? `You played White against ${name(info.black, info.blackRank, "Black")}`
    : `${name(info.black, info.blackRank, "Black")} against ${name(info.white, info.whiteRank, "White")}`;
  return [sides, sizeText(info.size), plural(lineLength, "move")].join(" · ");
}

/** Whose moves to look at. The person who played one of the sides sees only their own. */
function Sides({ game }: { game: GameView }) {
  const picked = useStore((s) => s.reviewSide);
  const button = (side: Color) => {
    const name = game.info[side] || colorName(side);
    return (
      <button type="button" aria-pressed={picked === side} title={name} aria-label={name === colorName(side) ? name : `${colorName(side)}, ${name}`} onClick={() => set({ reviewSide: side })}>
        <i className={`go-stone go-stone-${side === "black" ? "b" : "w"}`} aria-hidden="true" /><span className="go-ellipsis">{name}</span>
      </button>
    );
  };
  return (
    <span className="go-seg view-sides" role="group" aria-label="Whose moves to review">
      <button type="button" aria-pressed={picked === null} onClick={() => set({ reviewSide: null })}>Both</button>
      {button("black")}
      {button("white")}
    </span>
  );
}

export default function Review({ onBack, onGoto, onTry }: { onBack: () => void; onGoto: (moveNumber: number) => void; onTry: (moveNumber: number) => void }) {
  const game = useStore((s) => s.game);
  const engine = useStore((s) => s.engine);
  const { review, side, error, retry } = useReview(game, useStore((s) => s.reviewSide));
  const [saving, setSaving] = useState(false);
  useEscape(onBack);

  if (!game || game.line.length === 0) {
    return (
      <main className="view-main view-page view-empty">
        <Icon name="flag" />
        <h1 className="go-title-2">There is nothing to review yet</h1>
        <p className="go-dim">Play a game, or open one from the library.</p>
        <div className="view-empty-actions"><button type="button" className="go-btn go-btn-suggested" onClick={onBack}>Back to the board</button></div>
      </main>
    );
  }
  const save = async () => {
    setSaving(true);
    try {
      await api.gameSave();
      toast("Saved to your library.");
    } catch (e) {
      toast(errorText(e));
    }
    setSaving(false);
  };
  const running = !!review && review.analysed < review.total;
  const whose = game.you ?? side;
  const counts = (m: MoveItem) => !whose || m.color === whose;
  // Moves that may be mistakes, and wait for the longer look that decides it.
  const open = running ? game.line.filter((m) => m.checking && counts(m)).length : 0;
  const without = noVerdicts(engine);
  const noEngine = engine && !canCheck(engine);
  // Not while the engine works: more of them come and go then.
  const short = review && (!running || noEngine) ? game.line.filter((m) => m.short && counts(m)).length : 0;
  return (
    <main className="view-main view-page">
      <div className="view-review">
        <div className="view-review-head">
          <div className="go-spacer">
            <h1 className="go-title-1">{review?.headline ?? "Review"}</h1>
            <span className="go-dim">{subtitle(game)}</span>
          </div>
          {!game.you && <Sides game={game} />}
          {!game.saved && <button type="button" className="go-btn" disabled={saving} onClick={() => void save()}><Icon name="library" />Save to library</button>}
          <button type="button" className="go-btn go-btn-suggested" onClick={() => onGoto(0)}><Icon name="play" />Walk through the game</button>
        </div>
        {error && <div className="view-notice" role="alert"><Icon name="warn" className="view-warn" /><span className="go-spacer">{error}</span><button type="button" className="go-btn go-btn-small" onClick={retry}>Try again</button></div>}
        {!review && !error && <p className="go-dim" role="status">Reading the game…</p>}
        {running && (noEngine ? (
          <div className="view-notice" role="status">
            <Icon name="warn" className="view-warn" />
            <span className="go-spacer"><b>{plural(review.total - review.analysed, "move")} not checked.</b> {without ? "That needs the strong network. Download it in Settings, and the review fills in by itself." : engine.state === "missing" ? "Install the engine in Settings, and the review fills in by itself." : engine.message ?? "The engine stopped. Start it again in Settings."}</span>
          </div>
        ) : (
          <div className="view-running" role="status">
            <span><Icon name="spinner" /> Checked {review.analysed} of {review.total} moves. {open > 0 ? `${plural(open, "move")} ${open === 1 ? "gets" : "get"} a longer look before anything is said about ${open === 1 ? "it" : "them"}.` : "More may still turn up."}</span>
            <span className="go-progress" role="progressbar" aria-label="Moves checked" aria-valuemin={0} aria-valuemax={review.total} aria-valuenow={review.analysed}><span style={{ width: `${(review.analysed / review.total) * 100}%` }} /></span>
          </div>
        ))}
        {review && (
          <>
            <Turns line={game.line} review={review} side={game.you ? null : side} onGoto={onGoto} />
            {review.analysed > 0 && <Summary line={game.you ? game.line : game.line.filter(counts)} review={review} running={running} />}
            <Again game={game} review={review} running={running} sure={short === 0} onGoto={onGoto} onTry={onTry} />
            {short > 0 && <p className="go-caption go-dim">{shortLooks(short, !noEngine)}</p>}
          </>
        )}
      </div>
    </main>
  );
}

/** Best part, costliest part, and the one thing to practise. */
function Summary({ line, review, running }: { line: MoveItem[]; review: Findings; running: boolean }) {
  const { phases, practise } = review;
  const each = (p: Findings["phases"][number]) => p.lost / Math.max(1, p.to - p.from + 1);
  const best = phases.length > 1 ? phases.reduce((a, b) => (each(b) < each(a) ? b : a)) : null;
  const worst = phases.length ? phases.reduce((a, b) => (b.lost > a.lost ? b : a)) : null;
  const lost = !!worst && worst.lost >= 0.5;
  const bad = lost ? review.moves.filter((m) => m.moveNumber >= worst.from && m.moveNumber <= worst.to).length : 0;
  // The list below names only the costliest moves of the game, so this part may have others.
  const others = lost && line.some((m) => m.number >= worst.from && m.number <= worst.to && (m.verdict === "mistake" || m.verdict === "blunder"));
  return (
    <div className="view-tiles">
      {/* Until every move is checked, "best part" would only mean "not looked at yet". */}
      {best && best !== worst && !running && <Tile label="Best part" title={phaseName(best.phase)} text={best.lost < 0.5 ? `Close to even for ${plural(best.to - best.from + 1, "move")}` : `${pointsText(best.lost)} lost in ${plural(best.to - best.from + 1, "move")}`} />}
      {lost && <Tile label={running ? "Most points lost so far" : "Most points lost"} title={phaseName(worst.phase)} text={`${pointsText(worst.lost)} lost${bad ? `, ${plural(bad, "move")} to look at again` : others ? "" : " in small steps"}`} />}
      {practise && <Tile label="Practise next" title={practise.title} text={practise.text} />}
    </div>
  );
}
const Tile = ({ label, title, text }: { label: string; title: string; text: string }) => (
  <div className="go-note view-tile"><span className="go-dim go-caption">{label}</span><b>{title}</b><span className="go-caption go-dim">{text}</span></div>
);

function Again({ game, review, running, sure, onGoto, onTry }: { game: GameView; review: Findings; running: boolean; /** Every move was checked in full. */ sure: boolean; onGoto: (move: number) => void; onTry: (move: number) => void }) {
  const { moves } = review;
  if (moves.length === 0) {
    if (running) return null;
    return <div className="view-notice"><Icon name="check" className="view-ok" /><span>{sure ? "No move cost enough to be a mistake. Well played." : "No mistake was found."}</span></div>;
  }
  const { size } = game.info;
  return (
    <section aria-labelledby="again">
      <h2 id="again" className="go-title-3 view-again-title">{NUMBERS[moves.length] ?? moves.length} {moves.length === 1 ? "move" : "moves"} to look at again</h2>
      <ul className="go-list">
        {moves.map(({ moveNumber, note, board }) => {
          const move = game.line[moveNumber - 1];
          return (
            <li key={moveNumber} className="go-row view-again">
              <button type="button" className="view-again-board" aria-label={`Open move ${moveNumber} on the board`} onClick={() => onGoto(moveNumber)}>
                <BoardThumb board={board} size={size} label={`Position after move ${moveNumber}`} last={move && toXY(move.point, size)} />
              </button>
              <div className="go-row-text view-again-text">
                <span className="view-again-head">{note.verdict && <VerdictChip verdict={note.verdict} loss={move?.loss} />}<b className="go-num">Move {moveNumber}{move && ` · ${game.you ? "" : `${colorName(move.color)} `}${move.point}`}</b></span>
                <NoteText text={note.text} />
                <span className="go-note-actions">
                  {/* While the game goes on, nothing else can be played on its board. */}
                  {!isLive(game) && <button type="button" className="go-btn go-btn-small" onClick={() => onTry(moveNumber)}><Icon name="undo" />Try again from here</button>}
                  <button type="button" className="go-btn go-btn-flat go-btn-small" onClick={() => onGoto(moveNumber)}><Icon name="chat" />Ask about it</button>
                </span>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
