import { hint, saveSettings, set, toggleBetter, undo, useStore, get } from "../lib/store";
import type { GameView, Hint, Note, ThreadEntry, Verdict } from "../lib/types";
import { isLive } from "../lib/board";
import { Icon, type IconName } from "./Icon";
import { Rich } from "./Rich";
import { SourceChip } from "./SourceChip";

export const VERDICTS: Record<Verdict, { icon: IconName; word: string }> = {
  best: { icon: "star", word: "Best move" }, good: { icon: "check", word: "Good move" }, slack: { icon: "minus", word: "Slack move" },
  mistake: { icon: "warn", word: "Mistake" }, blunder: { icon: "alert", word: "Blunder" },
};

/** An icon, a word and the points. Never colour alone. */
export function VerdictChip({ verdict, loss }: { verdict: Verdict; loss?: number | null }) {
  const { icon, word } = VERDICTS[verdict];
  const points = loss && Math.round(loss) >= 1 && verdict !== "best" && verdict !== "good" ? ` · ${Math.round(loss)} ${Math.round(loss) === 1 ? "point" : "points"}` : "";
  return <span className={`go-verdict go-verdict-${verdict}`}><Icon name={icon} />{word}{points}</span>;
}

function Sources({ note }: { note: Pick<Note, "sources"> | Pick<Hint, "sources"> }) {
  return note.sources.length > 0 && <div className="sources">{note.sources.map((s, i) => <SourceChip key={i} {...s} />)}</div>;
}

export function MoveNote({ entry, view }: { entry: Extract<ThreadEntry, { kind: "note" }>; view: GameView }) {
  const { note, moveNumber } = entry;
  const better = useStore((s) => s.better[moveNumber]);
  const settled = useStore((s) => s.settled.includes(entry.id));
  const offer = useStore((s) => s.settings?.offerTakeBack ?? true);
  const move = view.line[moveNumber - 1];
  const bad = note.verdict === "slack" || note.verdict === "mistake" || note.verdict === "blunder";

  if (note.verdict && !bad)
    return <div className="go-answer verdict-line"><VerdictChip verdict={note.verdict} /><div><Rich text={note.text} moveNumber={moveNumber} /><Sources note={note} /></div></div>;

  const live = isLive(view);
  const phase = note.verdict === null && /opening|middle game|endgame/i.test(note.title);

  const takeBack = live && offer && entry.canTakeBack && !settled;
  // Of two people the other one may have answered already. Then that move goes too.
  const both = !!view.twoPeople && moveNumber < view.line.length;
  return (
    <div className="go-note">
      <div className="go-note-head">
        {note.verdict && <VerdictChip verdict={note.verdict} loss={move?.loss} />}
        {phase && <Icon name="flag" />}
        {note.title && (note.verdict ? <span className="go-dim">{note.title}</span> : <b>{note.title}</b>)}

      </div>
      <Rich text={note.text} moveNumber={moveNumber} />
      {better && <Rich text={better.text} moveNumber={moveNumber} />}
      <Sources note={{ sources: better ? [...note.sources, ...better.sources] : note.sources }} />
      {bad && (
        <div className="go-note-actions">
          {takeBack && <button className="go-btn go-btn-small" onClick={() => undo(view.twoPeople ? move?.node : undefined)}><Icon name="undo" />{both ? "Take back both moves" : "Take back"}</button>}
          <button className="go-btn go-btn-small" aria-pressed={!!better} onClick={() => toggleBetter(moveNumber)}><Icon name="eye" />{better ? "Hide the better move" : "Show the better move"}</button>
          {takeBack && <button className="go-btn go-btn-flat go-btn-small" onClick={() => set({ settled: [...get().settled, entry.id] })}>Play on</button>}
        </div>
      )}
      {phase && live && (
        <div className="go-note-actions">
          {/endgame/i.test(note.title) && moveNumber >= view.moveNumber - 1 && <button className="go-btn go-btn-small" onClick={() => hint("area")}><Icon name="bulb" />{view.twoPeople ? "Show where the biggest move is" : "Quiz me on the biggest move"}</button>}
          <button className="go-btn go-btn-flat go-btn-small" onClick={() => saveSettings({ phaseNotices: false })}>Don't announce this</button>
        </div>
      )}
    </div>
  );
}

const STEPS = { area: ["1 of 3", "where"], idea: ["2 of 3", "the idea"], move: ["3 of 3", "the move"] } as const;

/** Where to look, then why, then the move. Each step waits until it is asked for. */
export function HintNote({ value, moveNumber }: { value: Hint; moveNumber: number }) {
  const busy = useStore((s) => s.hintBusy);
  const [count, what] = STEPS[value.step];
  return (
    <div className="go-answer">
      <div className="go-answer-head"><Icon name="bulb" /><span>Hint {count} · {what}</span></div>
      <Rich text={value.text} moveNumber={moveNumber} />
      <Sources note={value} />
      {value.step !== "move" && (
        <div className="go-note-actions">
          <button className="go-btn go-btn-small" disabled={busy} onClick={() => hint()}><Icon name="bulb" />{value.step === "area" ? "Next hint: the idea" : "Next hint: the move"}</button>
          {value.step === "area" && <button className="go-btn go-btn-flat go-btn-small" disabled={busy} onClick={() => hint("move")}>Show the move</button>}
        </div>
      )}
    </div>
  );
}
