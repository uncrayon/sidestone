import { memo, useEffect, useRef, type KeyboardEvent } from "react";
import { colorName, isLive, lead, type Shown } from "../lib/board";
import { canCheck, noVerdicts } from "../lib/engine";
import { get, go, gotoMove, set, step, useStore } from "../lib/store";
import type { GameView, MoveItem, Phase } from "../lib/types";
import { Icon } from "./Icon";
import { groupTitle, yours } from "../lib/suggest";
import { VERDICTS } from "./MoveNote";
import { ScoreGraph } from "./ScoreGraph";

const PHASES: [Phase, string][] = [["opening", "Opening"], ["middle", "Middle game"], ["endgame", "Endgame"]];
export const phaseName = (p: Phase) => (p === "finished" ? "Finished" : PHASES.find(([id]) => id === p)![1]);

/** Only points at the place. A real move number would also play out the engine's line and give the answer away. */
const ELSEWHERE = -1;

/** A row that points at a place on the board. */
function Chance({ letter, danger, title, text, point }: { letter: string; danger?: boolean; title: string; text: string; point: string }) {
  const pinned = useStore((s) => s.preview?.pinned === true && s.preview.point === point);
  const show = () => !get().preview?.pinned && set({ preview: { point, moveNumber: ELSEWHERE, pinned: false } });
  const hide = () => !get().preview?.pinned && set({ preview: null });
  return (
    <button className="go-chance" aria-pressed={pinned} onPointerEnter={show} onPointerLeave={hide} onFocus={show} onBlur={hide} onClick={() => set({ preview: pinned ? null : { point, moveNumber: ELSEWHERE, pinned: true } })}>
      <span className="go-letter" data-kind={danger ? "danger" : undefined}>{letter}</span>
      <span><b>{title}</b><small>{text}</small></span>
    </button>
  );
}


/** A move that may be a mistake. The icon stands still: dozens of spinners drew the window all the time, also out of sight. */
const Open = ({ able }: { able: boolean }) => (
  <span className="go-caption go-dim move-checking" title={able ? "This may be a mistake. A longer look will tell." : "This may be a mistake. The strong network does not run, so it can't be checked."}><Icon name="clock" />{able ? "Checking" : "Not checked"}</span>
);

const MoveRow = memo(function MoveRow({ move, current, first, able }: { move: MoveItem; current: boolean; first: boolean; able: boolean }) {
  const look = move.verdict && move.verdict !== "good" ? VERDICTS[move.verdict] : null;
  return (
    <button className="go-row go-row-btn move-row" aria-current={current ? "true" : undefined} tabIndex={current || first ? 0 : -1} onClick={() => gotoMove(move.number)}>
      <span className="go-caption go-dim go-num">{move.number}</span>
      <i className={`go-stone go-stone-${move.color === "black" ? "b" : "w"}`} title={colorName(move.color)} />
      <b className="go-spacer">{move.point === "pass" ? "Pass" : move.point}</b>
      {look ? <span className={`go-verdict go-verdict-${move.verdict}`}><Icon name={look.icon} />{look.word}</span> : move.checking ? <Open able={able} /> : move.key && <span className="go-source go-source-record"><Icon name="star" />Key move</span>}
    </button>
  );
});

function MoveList({ view }: { view: GameView }) {
  const able = useStore((s) => canCheck(s.engine));
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const list = ref.current;
    const row = list?.querySelector<HTMLElement>('[aria-current="true"]');
    if (!list) return;
    if (!row) list.scrollTop = 0;
    // Only the list scrolls: scrollIntoView could move the window as well.
    else {
      if (list.contains(document.activeElement)) row.focus({ preventScroll: true });
      list.scrollTop = row.offsetTop - list.offsetTop - (list.clientHeight - row.offsetHeight) / 2;
    }
  }, [view.node]);
  // The list is one stop for the Tab key. Up and down go move by move here, not ten as elsewhere.
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
    e.preventDefault();
    e.stopPropagation();
    set({ playing: false });
    void step(e.key === "ArrowUp" ? -1 : 1);
  };
  return (
    <div className="moves" ref={ref} role="group" aria-label="Moves" onKeyDown={onKey}>
      {view.line.map((m) => <MoveRow key={m.node} move={m} current={m.number === view.moveNumber} first={view.moveNumber === 0 && m.number === 1} able={able} />)}
    </div>
  );
}

function Score({ view }: { view: GameView }) {
  const engine = useStore((s) => s.engine);
  const f = view.facts;
  if (f?.score == null) {
    if (engine?.state === "missing")
      return <><p className="go-dim">Score and territory need the engine.</p><button className="go-btn go-btn-small" onClick={() => go({ name: "settings", section: "engine" })}>Set up the engine</button></>;
    if (engine?.state === "failed")
      return <><p className="go-dim">The engine stopped. {engine.message}</p><button className="go-btn go-btn-small" onClick={() => go({ name: "settings", section: "engine" })}>Engine settings</button></>;
    if (engine?.state === "ready" && !view.thinking) return <p className="go-dim">No score for this position yet.</p>;
    return <p className="go-dim waiting"><Icon name="spinner" />{engine?.state === "tuning" ? "Getting the engine ready. The first time takes a few minutes." : engine?.state === "starting" ? "Starting the engine" : "Working out the score"}</p>;
  }
  // The count of a finished game is exact; the engine's last guess would only contradict it.
  const counted = view.kind === "play" && view.ended && !view.variation && view.moveNumber === view.lineLength ? /^([BW])\+(\d+(?:\.\d+)?)$/.exec(view.result ?? "") : null;
  const score = counted ? Number(counted[2]) * (counted[1] === "B" ? 1 : -1) : f.score;
  // Ten points on a big board are worth about five on 9×9.
  const share = Math.max(6, Math.min(94, 50 + score * 2 * (19 / view.info.size)));
  const chance = f.winrate == null || counted ? null : Math.round((score >= 0 ? f.winrate : 1 - f.winrate) * 100);
  const leader = score >= 0 ? "Black" : "White";
  const says = `${lead(score)}. ${chance === null ? "" : `${leader} wins about ${chance}% of games from here between strong players.`}`;
  const [note, why] = counted ? ["final score", ""] : f.depth === "quick" ? ["quick estimate", "From the small network. The strong one has not looked at this position yet."] : f.depth === "first" ? ["first look", "From a short look of the strong network. A longer one follows where it matters."] : f.phase === "endgame" ? ["if both play well from here", ""] : ["with good play", ""];
  return (
    <>
      <div className="score-line"><span className="go-figure">{lead(score)}</span><span className="go-caption go-dim" title={why}>{note}</span></div>
      <div className="go-balance" role="img" aria-label={says} title={says}><span style={{ width: `${share}%` }} /></div>
      {!counted && f.blackPoints !== null && f.whitePoints !== null && (
        <div className="go-caption go-num points">
          <span title="Black's points"><i className="go-stone go-stone-b" />about {Math.round(f.blackPoints)}</span>
          <span title="White's points">about {Math.round(f.whitePoints)}{view.info.komi ? ", with komi" : ""}<i className="go-stone go-stone-w" /></span>
        </div>
      )}
    </>
  );
}

export const checkingText = ({ point, color }: Pick<MoveItem, "point" | "color">, twoPeople: boolean) =>
  twoPeople ? (point === "pass" ? `Checking ${colorName(color)}'s pass` : `Checking the move at ${point}`) : point === "pass" ? "Checking your pass" : `Checking your move at ${point}`;

export function PositionPanel({ view, shown, quiet }: { view: GameView; shown: Shown; quiet: boolean }) {
  const f = view.facts;
  const without = useStore((s) => noVerdicts(s.engine));
  const able = useStore((s) => canCheck(s.engine));
  const at = f ? PHASES.findIndex(([id]) => id === f.phase) : -1;
  const areas = shown.opportunities ? (f?.opportunities ?? []) : [];
  // The coach says nothing about a possible mistake before the longer look is done, so this says why it is silent.
  // Of two people both hear about their moves.
  const own = isLive(view) && !quiet ? (view.twoPeople ? view.line.slice(-2) : view.line.filter((m) => m.color === view.you).slice(-1)) : [];
  const waits = able ? own.filter((m) => m.checking) : [];
  const groups = quiet || (!isLive(view) && !shown.danger) ? [] : (f?.groups ?? []).filter((g) => g.status === "atari" || g.status === "weak").sort((a, b) => Number(b.color === view.you) - Number(a.color === view.you)).slice(0, 3);
  return (
    <>
      <section className="go-section">
        <h2 className="go-group-label">Position</h2>
        <Score view={view} />
        {without && <><p className="go-caption go-dim phase-text">{without}.</p><button type="button" className="go-btn go-btn-small" onClick={() => go({ name: "settings", section: "engine" })}>Get the network</button></>}
      </section>
      {f && (
        <section className="go-section spaced">
          <div className="go-phase" role="group" aria-label={`Phase: ${phaseName(f.phase)}`}>
            {PHASES.map(([id, name], i) => (
              <span key={id} aria-current={i === at ? "step" : undefined} data-done={at < 0 || i < at ? "true" : undefined}>{name}</span>
            ))}
          </div>
          <p className="go-caption go-dim phase-text">{f.phaseText}</p>
        </section>
      )}
      {isLive(view) && view.line.some((m) => m.scoreAfter !== null) && (
        <section className="go-section spaced">
          <h2 className="go-group-label">Score by move</h2>
          <ScoreGraph view={view} height={74} />
          <div className="go-caption go-dim go-num graph-ends"><span>1</span><span>Move {view.moveNumber}</span></div>
          {waits.map((m) => <p key={m.node} className="go-caption go-dim move-checking phase-text" role="status"><Icon name="spinner" />{checkingText(m, !!view.twoPeople)}</p>)}
        </section>
      )}
      {areas.length > 0 && (
        <section className="go-section spaced">
          <h2 className="go-group-label">{f?.phase === "endgame" ? "Borders still open" : "Worth a look"}</h2>
          {areas.map((a) => <Chance key={a.label} letter={a.label} title={a.name} text={yours(a.text, view.you)} point={a.center} />)}
        </section>
      )}
      {groups.length > 0 && (
        <section className="go-section spaced">
          <h2 className="go-group-label">Watch out</h2>
          {groups.map((g) => <Chance key={g.stones[0]} letter="!" danger title={groupTitle(g, view.you)} text={g.text} point={g.stones[0]} />)}
        </section>
      )}
      {!isLive(view) && (
        <section className="go-section spaced moves-section">
          <h2 className="go-group-label">Moves</h2>
          <MoveList view={view} />
        </section>
      )}
    </>
  );
}
