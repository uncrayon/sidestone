import { useState } from "react";
import { api, errorText, pickFile } from "../../lib/backend";
import { refreshEngine, saveSettings, set, toast, useStore } from "../../lib/store";
import { judgingSays, noVerdicts } from "../../lib/engine";
import type { EngineAsset, EngineStatus, Settings } from "../../lib/types";
import { Icon } from "../Icon";
import { installAsset, useDownloads } from "./downloads";
import { bytesText, plural } from "./format";
import { visitSteps, visitText } from "./levels";
import { Confirm, DownloadRow, Group, Row, Segments, SliderRow, Status } from "./parts";

type EngineSettings = Settings["engine"];
const saveEngine = (now: Settings, patch: Partial<EngineSettings>) => void saveSettings({ engine: { ...now.engine, ...patch } });

const STATE: Record<EngineStatus["state"], { kind: "ok" | "warn" | "busy"; name: string; says: string }> = {
  missing: { kind: "warn", name: "Not installed", says: "Download the parts below. Until then the coach cannot judge moves" },
  starting: { kind: "busy", name: "Starting", says: "This takes a few seconds" },
  tuning: { kind: "busy", name: "Tuning", says: "Testing what suits this computer best. Only the first start does this, and it can take several minutes" },
  ready: { kind: "ok", name: "Ready", says: "Runs on this computer" },
  failed: { kind: "warn", name: "Not working", says: "The engine stopped. Start it again" },
};

const sum = (list: EngineAsset[]) => list.reduce((n, a) => n + a.bytes, 0);

export function AssetRow({ asset: a }: { asset: EngineAsset }) {
  const downloads = useDownloads();
  const [removing, setRemoving] = useState(false);
  const install = () => void installAsset(a.id, a.bytes);
  const size = a.bytes > 0 ? ` · ${bytesText(a.bytes)}` : "";
  return (
    <DownloadRow title={a.name} text={<span title={a.terms}>{size ? a.text.replace(/\.$/, "") : a.text}{size}</span>} progress={downloads[a.id]} onRetry={install}>
      {a.installed ? (
        <>
          <Status kind="ok">{a.included ? "Included" : "Installed"}</Status>
          {a.available && <button type="button" className="go-btn go-btn-flat go-btn-icon go-btn-small" aria-label={`Remove ${a.name}`} title="Remove" onClick={() => setRemoving(true)}><Icon name="trash" /></button>}
        </>
      ) : a.available ? (
        <button type="button" className="go-btn go-btn-small" aria-label={`Download ${a.name}`} onClick={install}><Icon name="dl" />Download</button>
      ) : (
        <span className="go-caption go-dim view-reason">{a.reason ?? "Not available for this computer."}</span>
      )}
      {removing && (
        <Confirm
          title={`Remove ${a.name}?`} action="Remove" text={`This frees ${bytesText(a.bytes)}. You can download it again later.`}
          onDo={async () => {
            await api.assetRemove(a.id);
            set({ engine: await api.engineStatus() });
          }}
          onClose={() => setRemoving(false)}
        />
      )}
    </DownloadRow>
  );
}

const OWN: { key: "path" | "config" | "quickNetwork" | "strongNetwork" | "humanNetwork"; title: string; text: string }[] = [
  { key: "path", title: "KataGo program", text: "Uses the installed one" },
  { key: "config", title: "Analysis settings file", text: "Uses the settings that come with Sidestone" },
  { key: "quickNetwork", title: "Quick network", text: "Uses the installed one" },
  { key: "strongNetwork", title: "Strong network", text: "Uses the installed one" },
  { key: "humanNetwork", title: "Human-like network", text: "Uses the installed one" },
];

export function EnginePage({ settings: s, engine }: { settings: Settings; engine: EngineStatus | null }) {
  const [restarting, setRestarting] = useState(false);
  const backend = useStore((st) => st.engine?.backend);
  const restart = async () => {
    setRestarting(true);
    try {
      await api.engineRestart();
    } catch (e) {
      toast(errorText(e));
    }
    setRestarting(false);
  };
  if (!engine) return <><h1 className="go-title-1">Engine</h1><p className="go-dim" role="status">Looking for the engine…</p></>;

  const programs = engine.assets.filter((a) => a.kind === "engine");
  // Of the builds of KataGo, one suits this computer. The others are for people who know better.
  const main = programs.filter((a) => a.installed || (a.recommended ?? a.available) || programs.length === 1);
  const others = programs.filter((a) => !main.includes(a));
  const installed = engine.assets.filter((a) => a.installed);
  const state = STATE[engine.state];
  const without = noVerdicts(engine);
  const steps = visitSteps(s.engine.checkedVisits);
  const cores = Math.max(navigator.hardwareConcurrency || 4, s.engine.threads);
  return (
    <>
      <h1 className="go-title-1">Engine</h1>
      <Group label="Engine · decides what is a good move">
        <div className="go-row">
          <span className="go-row-text">
            <b>{engine.version ? `KataGo ${engine.version.replace(/^v/, "")}` : "KataGo"}</b>
            <small>{engine.message ?? (engine.state === "ready" ? [`${state.says}.`, backend && `${backend},`, `${plural(s.engine.threads, "thread")}${without ? "." : ""}`, without].filter(Boolean).join(" ") : state.says)}</small>
          </span>
          <Status kind={state.kind}>{state.name}</Status>
          {engine.state === "missing" ? <button type="button" className="go-btn go-btn-flat go-btn-small" onClick={() => void refreshEngine()}>Look again</button> : <button type="button" className="go-btn go-btn-flat go-btn-small" disabled={restarting || engine.state === "starting"} onClick={() => void restart()}>Restart</button>}
        </div>
        <SliderRow
          title="Thinking for each move" text={`${s.engine.checkedVisits} visits: positions the strong network looks at. More is slower and more reliable`}
          value={steps.indexOf(s.engine.checkedVisits)} min={0} max={steps.length - 1} show={(i) => visitText(steps[i])} onChange={(i) => saveEngine(s, { checkedVisits: steps[i] })}
        />
        <Row title="How moves are checked" text={judgingSays(s.engine.judging, s.engine.checkedVisits, engine)}>
          <Segments
            label="How moves are checked" value={s.engine.judging} onChange={(judging) => saveEngine(s, { judging })}
            options={[{ value: "automatic", name: "Automatic" }, { value: "thorough", name: "Thorough" }, { value: "light", name: "Light" }]}
          />
        </Row>
        <SliderRow title="Processor threads" text={`This computer has ${navigator.hardwareConcurrency || "an unknown number of"}. Leave some for other programs`} value={s.engine.threads} min={1} max={cores} show={(n) => plural(n, "thread")} onChange={(threads) => saveEngine(s, { threads })} />
      </Group>
      <Group label="Parts" end={<span className="go-caption go-dim">{installed.length ? `${bytesText(sum(installed))} on this computer` : ""}</span>}>
        {main.map((a) => <AssetRow key={a.id} asset={a} />)}
        {engine.assets.filter((a) => a.kind === "network").map((a) => <AssetRow key={a.id} asset={a} />)}
      </Group>
      {others.length > 0 && (
        <details className="view-more">
          <summary>Other builds of KataGo</summary>
          <div className="go-list">{others.map((a) => <AssetRow key={a.id} asset={a} />)}</div>
        </details>
      )}
      <details className="view-more" open={OWN.some((o) => s.engine[o.key]) || undefined}>
        <summary>Use your own KataGo or networks</summary>
        <div className="go-list">
          {OWN.map(({ key, title, text }) => {
            const path = s.engine[key];
            return (
              <Row key={key} title={title} text={path ? <span className="view-path" title={path}>{path}</span> : text}>
                {path && <button type="button" className="go-btn go-btn-flat go-btn-small" aria-label={`Stop using your own file: ${title}`} onClick={() => saveEngine(s, { [key]: null })}>Use installed</button>}
                <button
                  type="button" className="go-btn go-btn-small" aria-label={`Choose a file: ${title}`}
                  onClick={async () => {
                    const file = await pickFile(`Choose: ${title}`);
                    if (file) saveEngine(s, { [key]: file });
                  }}
                >
                  Choose…
                </button>
              </Row>
            );
          })}
        </div>
      </details>
    </>
  );
}
