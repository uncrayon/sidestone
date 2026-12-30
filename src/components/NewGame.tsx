import { useEffect, useState, type ReactNode } from "react";
import { api } from "../lib/backend";
import { colorName, rankText } from "../lib/board";
import { goesWithout, maxName, opponentSays } from "../lib/engine";
import { newGame, useStore } from "../lib/store";
import type { CoachMode, Color, NewGame as Options, Rules, Settings } from "../lib/types";
import { Dialog } from "./Dialog";
import { Icon } from "./Icon";

const RANKS = [...Array.from({ length: 20 }, (_, i) => `${20 - i}k`), ...Array.from({ length: 9 }, (_, i) => `${i + 1}d`)];
const COACHING: [CoachMode, string, string][] = [
  ["quiet", "Quiet", "Nothing during the game. Review at the end."],
  ["mistakes", "Mistakes only", "Stops you when a move costs a lot. Hints when you ask."],
  ["guided", "Guided", "Areas worth looking at before each move, and notes on good moves too."],
];
/** To two people, who both hear what the coach says. */
const COACHING_TWO: Record<CoachMode, string> = {
  quiet: "Nothing during the game. Review at the end.",
  mistakes: "Speaks up when a move of either side costs a lot. Hints when you ask.",
  guided: "Areas worth looking at before each move, and notes on good moves of both sides too.",
};
/** As MAX_NAME in src-tauri/src/session.rs. */
const MAX_NAME = 30;
const HANDICAPS = [0, 2, 3, 4, 5, 6, 7, 8, 9];

/** With handicap stones White only gets the half point that rules out a draw. */
export const komiFor = (rules: Rules, handicap: number) => (handicap > 0 ? 0.5 : rules === "chinese" ? 7.5 : 6.5);
/** Two stones stronger than you: hard enough to teach, close enough to win against. */
const opponentFor = (level: string) => RANKS[Math.min(RANKS.length - 1, RANKS.indexOf(level) + 2)] ?? "10k";

function Seg<T extends string | number>({ label, value, options, onPick }: { label: string; value: T; options: [T, string][]; onPick: (v: T) => void }) {
  return (
    <span className="go-seg" role="group" aria-label={label}>
      {options.map(([id, name]) => <button key={id} type="button" aria-pressed={id === value} onClick={() => onPick(id)}>{name}</button>)}
    </span>
  );
}
const Row = ({ title, text, children }: { title: string; text?: string; children: ReactNode }) => (
  <div className="go-row"><span className="go-row-text"><b>{title}</b>{text && <small>{text}</small>}</span>{children}</div>
);

export function NewGame({ settings, onClose }: { settings: Settings; onClose: () => void }) {
  const engine = useStore((s) => s.engine);
  const open = useStore((s) => s.game);
  const [busy, setBusy] = useState(false);
  // Two people who just played most likely want another game, with their names in place.
  const [two, setTwo] = useState(!!open?.twoPeople);
  const typed = (color: Color) => (open?.twoPeople && open.info[color] !== colorName(color) ? open.info[color] : "");
  const [names, setNames] = useState({ black: typed("black"), white: typed("white") });
  // Without the human-like network only the engine as itself can start.
  const [o, setO] = useState<Omit<Options, "komi">>({ size: 19, you: "black", opponentRank: engine?.humanAvailable === false ? "max" : opponentFor(settings.level), handicap: 0, rules: "japanese", coach: settings.coach });
  const change = (patch: Partial<typeof o>) => setO((old) => ({ ...old, ...patch }));
  const komi = komiFor(o.rules, o.handicap);
  const max = o.size === 9 ? 5 : 9;
  // The human-like network takes seconds to load, so it starts now. If it can't, the
  // game says so. Two people do not need it, and it makes room for them.
  const ranked = !two && o.opponentRank !== "max" && engine?.humanAvailable !== false;
  useEffect(() => {
    if (ranked || two) api.gamePrepare(ranked ? o.size : null).catch(() => {});
  }, [ranked, two, o.size]);
  const start = async () => {
    setBusy(true);
    await newGame({ ...o, komi, ...(two && { names }) });
    setBusy(false);
  };
  const without = two ? goesWithout(engine) : null;
  return (
    <Dialog title="New game" width={620} onClose={onClose}>
      <form onSubmit={(e) => { e.preventDefault(); void start(); }}>
        <h1 className="go-title-2">New game</h1>
        <p className="go-dim dialog-intro">{two && "You take turns at this computer. "}Your level is set to {rankText(settings.level)}. You can change it in Settings.</p>
        <div className="go-list">
          <Row title="Opponent" text={two ? "You share the board, the coach and the conversation" : undefined}><Seg label="Opponent" value={two ? "person" : "sidestone"} options={[["sidestone", "Sidestone"], ["person", "Another person here"]]} onPick={(who) => setTwo(who === "person")} /></Row>
          {two && (["black", "white"] as const).map((color) => (
            <Row key={color} title={colorName(color)} text={color === "black" ? "Names are optional and stay on this computer" : undefined}>
              <span className="go-entry player-name"><i className={`go-stone go-stone-${color === "black" ? "b" : "w"}`} aria-hidden="true" /><input type="text" aria-label={`Name of the player with the ${color} stones`} placeholder={colorName(color)} maxLength={MAX_NAME} autoComplete="off" spellCheck={false} value={names[color]} onChange={(e) => setNames({ ...names, [color]: e.target.value })} /></span>
            </Row>
          ))}
          <Row title="Board"><Seg label="Board" value={o.size} options={[[9, "9×9"], [13, "13×13"], [19, "19×19"]]} onPick={(size) => change({ size, handicap: size === 9 ? Math.min(5, o.handicap) : o.handicap })} /></Row>
          {!two && <Row title="Strength" text={opponentSays(o.opponentRank, engine)}>
            <select className="go-select" aria-label="Strength" value={o.opponentRank} onChange={(e) => change({ opponentRank: e.target.value })}>
              {RANKS.map((r) => <option key={r} value={r}>{rankText(r)}</option>)}
              <option value="max">{maxName(engine)}</option>
            </select>
          </Row>}
          {!two && <Row title="You play"><Seg label="You play" value={o.you} options={[["black", "Black"], ["white", "White"], ["random", "Random"]]} onPick={(you) => change({ you })} /></Row>}
          <Row title="Handicap"><Seg label="Handicap stones" value={o.handicap} options={HANDICAPS.filter((h) => h <= max).map((h) => [h, h ? String(h) : "None"])} onPick={(handicap) => change({ handicap })} /></Row>
          <Row title="Rules" text={`Komi ${komi}`}><Seg label="Rules" value={o.rules} options={[["japanese", "Japanese"], ["chinese", "Chinese"]] as [Rules, string][]} onPick={(rules) => change({ rules })} /></Row>
        </div>
        {without && <p className="go-note new-without" role="status"><Icon name="alert" /><span>{without}</span></p>}
        <h2 className="go-group-label coaching-label">Coaching in this game</h2>
        <div className="coaching" role="group" aria-label="Coaching in this game">
          {COACHING.map(([id, name, text]) => (
            <button key={id} type="button" className="go-btn" aria-pressed={o.coach === id} onClick={() => change({ coach: id })}><span>{name}</span><span className="go-caption go-dim">{two ? COACHING_TWO[id] : text}</span></button>
          ))}
        </div>
        <div className="dialog-end">
          <button type="button" className="go-btn go-btn-flat" onClick={onClose}>Cancel</button>
          <button type="submit" data-first className="go-btn go-btn-suggested" disabled={busy}>Start game</button>
        </div>
      </form>
    </Dialog>
  );
}
