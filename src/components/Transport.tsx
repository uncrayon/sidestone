import { FAR, go, gotoInGame, mainLine, saveSettings, set, step, useStore } from "../lib/store";
import type { GameView } from "../lib/types";
import { Icon, type IconName } from "./Icon";
import { ScoreGraph } from "./ScoreGraph";
import { tryText } from "../lib/tries";

const SPEEDS = [1, 3, 10];

/** Starts or stops the replay. At the end it starts again from the first move. */
export async function togglePlaying(view: GameView, playing: boolean) {
  if (playing) return set({ playing: false });
  if (view.moveNumber >= view.lineLength) await step(-FAR);
  set({ playing: true });
}

/** Stepping through a game that is over, by hand or by itself. */
export function Transport({ view }: { view: GameView }) {
  const playing = useStore((s) => s.playing);
  const checking = useStore((s) => s.checking);
  const trying = useStore((s) => s.trying);
  const canCheck = useStore((s) => s.engine?.state === "ready" && s.engine.checkedAvailable !== false);
  const settings = useStore((s) => s.settings);
  if (!settings) return null;
  const { replaySeconds, stopAtKeyMoves } = settings;
  const jump = (name: IconName, label: string, by: number) => (
    <button className="go-btn go-btn-flat go-btn-icon" aria-label={label} title={label} disabled={by < 0 ? view.moveNumber === 0 : view.moveNumber >= view.lineLength} onClick={() => { set({ playing: false }); void step(by); }}>
      <Icon name={name} />
    </button>
  );
  return (
    <div className="replay">
      {trying ? (
        <div className="variation" role="status">
          <span>{tryText(trying, view, canCheck)}</span>
          {view.variation && <button className="go-btn go-btn-small" onClick={() => gotoInGame(trying.number - 1)}><Icon name="undo" />Try another</button>}
          <button className="go-btn go-btn-flat go-btn-small" onClick={async () => { await mainLine(); set({ trying: null }); }}><Icon name="back" />Back to the game</button>
        </div>
      ) : view.variation ? (
        <div className="variation" role="status">
          <span><b>You are trying your own moves.</b> The game itself has not changed.</span>
          <button className="go-btn go-btn-small" onClick={mainLine}><Icon name="back" />Back to the game</button>
        </div>
      ) : (
        <div className="graph-place">
          <ScoreGraph view={view} height={50} />
          {checking && <span className="go-caption checking" role="status"><Icon name="spinner" />Checking this move</span>}
        </div>
      )}
      <div className="go-transport">
        {jump("first", "First move", -FAR)}
        {jump("prev", "Previous move", -1)}
        <button className="go-btn go-btn-suggested go-play" aria-label={playing ? "Pause" : "Play"} title={playing ? "Pause (Space)" : "Play (Space)"} disabled={view.lineLength === 0} onClick={() => togglePlaying(view, playing)}><Icon name={playing ? "pause" : "play"} /></button>
        {jump("next", "Next move", 1)}
        {jump("last", "Last move", FAR)}
        <span className="go-num move-count"><b>{view.moveNumber}</b> <span className="go-dim">of {view.lineLength}</span></span>
        <span className="go-spacer" />
        <span className="go-seg" role="group" aria-label="Seconds between moves">
          {SPEEDS.map((s) => <button key={s} aria-pressed={replaySeconds === s} aria-label={`${s} ${s === 1 ? "second" : "seconds"}`} onClick={() => saveSettings({ replaySeconds: s })}>{s} s</button>)}
        </span>
        <button className="go-btn go-btn-flat key-moves" aria-pressed={stopAtKeyMoves} title="Stop the replay at key moves" aria-label="Stop at key moves" onClick={() => saveSettings({ stopAtKeyMoves: !stopAtKeyMoves })}><Icon name="flag" /><span className="wide">Stop at key moves</span></button>
        {view.kind === "play" && <button className="go-btn" onClick={() => go({ name: "review" })}>Review</button>}
      </div>
    </div>
  );
}
