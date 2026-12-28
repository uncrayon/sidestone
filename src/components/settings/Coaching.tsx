import { useRef } from "react";
import { rankText } from "../../lib/board";
import { saveSettings } from "../../lib/store";
import type { CoachMode, Settings } from "../../lib/types";
import { plural } from "./format";
import { levelsWith, limits } from "./levels";
import { Group, Row, Segments, SliderRow, SwitchRow } from "./parts";

const MODES: { value: CoachMode; name: string; says: string }[] = [
  { value: "quiet", name: "Quiet", says: "Says nothing during the game. Everything is in the review" },
  { value: "mistakes", name: "Mistakes only", says: "Speaks up when a move costs too much" },
  { value: "guided", name: "Guided", says: "Also comments on good moves and on what to look for" },
];
const points = (n: number) => plural(n, "point");

export function LevelSelect({ id, value, onChange }: { id: string; value: string; onChange: (level: string) => void }) {
  return (
    <select id={id} className="go-select" value={value} onChange={(e) => onChange(e.target.value)}>
      {levelsWith(value).map((l) => <option key={l} value={l}>{rankText(l)}</option>)}
    </select>
  );
}

export function Coaching({ settings: s }: { settings: Settings }) {
  // What was chosen here. A limit that the other one pushed goes back to it as soon as it can.
  const chosen = useRef({ mistakePoints: s.mistakePoints, blunderPoints: s.blunderPoints });
  const cost = (patch: Parameters<typeof limits>[0]) => {
    const next = limits(patch, chosen.current);
    chosen.current = { ...chosen.current, ...patch };
    void saveSettings(next);
  };
  return (
    <>
      <h1 className="go-title-1">Coaching</h1>
      <Group label="During a game">
        <Row title="How much the coach says" text={MODES.find((m) => m.value === s.coach)?.says}>
          <Segments label="How much the coach says" value={s.coach} options={MODES} onChange={(coach) => void saveSettings({ coach })} />
        </Row>
        <Row title="Your level" text="Sets how things are explained" htmlFor="level">
          <LevelSelect id="level" value={s.level} onChange={(level) => void saveSettings({ level })} />
        </Row>
        <SliderRow title="A mistake costs more than" text="Checked by the strong network before the coach speaks up" value={s.mistakePoints} min={1} max={20} show={points} onChange={(mistakePoints) => cost({ mistakePoints })} />
        <SliderRow title="A blunder costs more than" text="Marked more strongly in the game and in the review" value={s.blunderPoints} min={2} max={40} show={points} onChange={(blunderPoints) => cost({ blunderPoints })} />
        <SwitchRow title="Offer to take the move back" checked={s.offerTakeBack} onChange={(offerTakeBack) => void saveSettings({ offerTakeBack })} />
        <SwitchRow title="Say when a new phase begins" text="Opening, middle game, endgame" checked={s.phaseNotices} onChange={(phaseNotices) => void saveSettings({ phaseNotices })} />
      </Group>
      <Group label="While replaying a game">
        <SliderRow title="Time for each move" value={s.replaySeconds} min={1} max={15} show={(n) => plural(n, "second")} onChange={(replaySeconds) => void saveSettings({ replaySeconds })} />
        <SwitchRow title="Stop at key moves" text="Mistakes, blunders and large captures" checked={s.stopAtKeyMoves} onChange={(stopAtKeyMoves) => void saveSettings({ stopAtKeyMoves })} />
        <SwitchRow title="Pause while I type a question" checked={s.pauseWhileTyping} onChange={(pauseWhileTyping) => void saveSettings({ pauseWhileTyping })} />
      </Group>
    </>
  );
}
