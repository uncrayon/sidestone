import { useEffect, useRef, useState, type RefObject } from "react";
import { rankText } from "../lib/board";
import { saveSettings, useStore } from "../lib/store";
import type { EngineAsset, Settings } from "../lib/types";
import { Icon } from "../components/Icon";
import { LevelSelect } from "../components/settings/Coaching";
import { installAsset, useDownloads } from "../components/settings/downloads";
import { AssetRow } from "../components/settings/EnginePage";
import { bytesText } from "../components/settings/format";
import { ModelSelect, ProviderList, useFreshProviders } from "../components/settings/ModelsPage";
import "./views.css";

const STEPS = ["Your level", "The engine", "A model"];

/** What to install so that everything works: one build of KataGo and the three networks. */
export function recommended(assets: EngineAsset[]): EngineAsset[] {
  const engines = assets.filter((a) => a.kind === "engine");
  const engine = engines.find((a) => a.installed) ?? engines.find((a) => a.recommended) ?? engines.find((a) => a.available) ?? engines[0];
  return [...(engine ? [engine] : []), ...assets.filter((a) => a.kind === "network" && (a.recommended ?? true))];
}

/** Whether the person has seen to the engine. What came inside the app was there before they did anything. */
export function engineDone(set: EngineAsset[], running: (id: string) => boolean): boolean {
  const own = set.filter((a) => !a.included);
  return own.length ? own.some((a) => a.installed || running(a.id)) : set.length > 0;
}

/** Three short questions at the first start. Each can be skipped, and changed later in Settings. */
export default function FirstRun({ onDone }: { onDone: () => void }) {
  const [step, setStep] = useState(0);
  const settings = useStore((s) => s.settings);
  const title = useRef<HTMLHeadingElement>(null);
  // Moves the reading position along, not on the very first page.
  const moved = useRef(false);
  useEffect(() => {
    if (moved.current) title.current?.focus();
    moved.current = true;
  }, [step]);
  const next = () => (step < STEPS.length - 1 ? setStep(step + 1) : onDone());
  if (!settings) return <main className="view-main" />;
  return (
    <main className="view-main view-page view-first">
      <div className="view-narrow">
        <ol className="go-phase view-steps" aria-label="Steps">
          {STEPS.map((name, i) => <li key={name}><span aria-current={i === step ? "step" : undefined} data-done={i < step ? "true" : undefined}>{name}</span></li>)}
        </ol>
        {step === 0 && <Level title={title} settings={settings} />}
        {step === 1 && <Engine title={title} />}
        {step === 2 && <Model title={title} settings={settings} />}
        <div className="view-line">
          {step > 0 && <button type="button" className="go-btn go-btn-flat" onClick={() => setStep(step - 1)}><Icon name="prev" />Back</button>}
          <span className="go-spacer" />
          {step < STEPS.length - 1 && <button type="button" className="go-btn go-btn-flat" onClick={onDone}>Skip all</button>}
          <NextButton step={step} settings={settings} onNext={next} />
        </div>
        {step === 0 && (
          <label className="go-caption go-dim view-first-look">
            <input className="go-switch" type="checkbox" role="switch" checked={settings.lookForUpdates} onChange={(e) => void saveSettings({ lookForUpdates: e.target.checked })} />
            <span>Ask github.com once a day whether there is a newer version. GitHub then sees your internet address, and nothing else about you.</span>
          </label>
        )}
        <p className="go-caption go-dim view-later">You can change all of this later in Settings.</p>
      </div>
    </main>
  );
}

/** Says "skip" as long as the step is not done. */
function NextButton({ step, settings, onNext }: { step: number; settings: Settings; onNext: () => void }) {
  const engine = useStore((s) => s.engine);
  const downloads = useDownloads();
  const model = useStore((s) => s.providers.some((p) => p.id === settings.ai.provider && p.state === "ready"));
  const done = step === 0 || (step === 1 ? engineDone(recommended(engine?.assets ?? []), (id) => downloads[id]?.state === "running") : model);
  const last = step === STEPS.length - 1;
  return <button type="button" className={`go-btn ${done ? "go-btn-suggested" : ""}`} onClick={onNext}>{last ? (done ? "Start" : "Start without a model") : done ? "Continue" : "Skip for now"}</button>;
}

type Title = RefObject<HTMLHeadingElement | null>;

function Level({ title, settings }: { title: Title; settings: Settings }) {
  return (
    <>
      <h1 ref={title} tabIndex={-1} className="go-title-1">Welcome to Sidestone</h1>
      <p className="view-first-text">Play and study Go with a coach beside the board. Roughly how strong are you? If you have not played for a while, take the level you remember: the coach explains more or less to suit it.</p>
      <div className="go-list">
        <div className="go-row">
          <span className="go-row-text"><label htmlFor="first-level"><b>Your level</b></label><small>30 kyu has just learned the rules. 1 kyu is almost dan</small></span>
          <LevelSelect id="first-level" value={settings.level} onChange={(level) => void saveSettings({ level })} />
        </div>
      </div>
      <p className="go-dim">{levelSays(settings.level)}</p>
    </>
  );
}
function levelSays(level: string): string {
  const m = /^(\d+)k$/.exec(level);
  const how = !m ? "short notes, with Go terms" : Number(m[1]) > 14 ? "everyday words, one idea at a time" : Number(m[1]) > 5 ? "plain notes, with rarer terms explained" : "notes that go straight to the point";
  return `For ${rankText(level)}: ${how}.`;
}

function Engine({ title }: { title: Title }) {
  const engine = useStore((s) => s.engine);
  const downloads = useDownloads();
  const set = recommended(engine?.assets ?? []);
  const waiting = set.filter((a) => a.available && !a.installed && downloads[a.id]?.state !== "running");
  const bytes = waiting.reduce((n, a) => n + a.bytes, 0);
  const included = set.some((a) => a.kind === "engine" && a.included);
  return (
    <>
      <h1 ref={title} tabIndex={-1} className="go-title-1">The engine judges the moves</h1>
      <p className="view-first-text">KataGo is a strong Go program that runs on this computer. The coach needs it to find mistakes, and to play against you. {included ? "It came with Sidestone and already draws the score and the territory. To judge your moves it needs the strong network, and to play like a person the human one." : "Without it you can still open, replay and save games, and play against another person at this computer."}</p>
      {waiting.length > 0 && (
        <div className="view-install">
          <span className="go-spacer"><b>Recommended for this computer</b><small className="go-dim">{bytesText(bytes)} to download. You can go on while it runs.</small></span>
          <button type="button" className="go-btn go-btn-suggested" onClick={() => waiting.forEach((a) => void installAsset(a.id, a.bytes))}><Icon name="dl" />{waiting.length === set.length ? "Install all" : "Install the rest"}</button>
        </div>
      )}
      {engine ? <div className="go-list">{set.map((a) => <AssetRow key={a.id} asset={a} />)}</div> : <p className="go-dim" role="status">Looking for the engine…</p>}
    </>
  );
}

function Model({ title, settings }: { title: Title; settings: Settings }) {
  const { checking, check } = useFreshProviders();
  return (
    <>
      <h1 ref={title} tabIndex={-1} className="go-title-1">A model answers your questions</h1>
      <p className="view-first-text">It puts the engine's findings into words, and you can ask it about any move. Your question, the board and the facts about it are sent to the model you choose. Without one, notes are shorter.</p>
      <ProviderList settings={settings} end={<button type="button" className="go-btn go-btn-flat go-btn-small" disabled={checking} onClick={() => void check()}><Icon name={checking ? "spinner" : "retry"} />Check again</button>} />
      <div className="go-list view-first-model"><ModelSelect settings={settings} /></div>
    </>
  );
}
