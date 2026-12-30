import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errorText, inTauri } from "../../lib/backend";
import { refreshProviders, saveSettings, toast, useStore } from "../../lib/store";
import type { AiProvider, Settings } from "../../lib/types";
import { Icon, type IconName } from "../Icon";
import { SourceChip } from "../SourceChip";
import { Confirm, Group, Row, Status, SwitchRow } from "./parts";

/** Saved as the provider when the person wants no model at all. */
export const NO_MODEL = "none";

/** What to type in a terminal, for the providers that use a plan. */
const PLANS: Record<string, { app: string; signIn: string; get: string }> = {
  claude: { app: "Claude Code", signIn: "claude auth login", get: "https://claude.com/product/claude-code" },
  codex: { app: "Codex", signIn: "codex login", get: "https://developers.openai.com/codex/cli" },
};

const openLink = (url: string) => {
  if (inTauri) void openUrl(url).catch((e) => toast(errorText(e)));
  else window.open(url, "_blank", "noopener");
};
const choose = (now: Settings, patch: Partial<Settings["ai"]>) => saveSettings({ ai: { ...now.ai, ...patch } });

function Command({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      toast("Could not copy. Select the command and copy it by hand.");
    }
  };
  return (
    <span className="view-command">
      <code>{text}</code>
      <button type="button" className="go-btn go-btn-flat go-btn-small" onClick={() => void copy()} aria-label={`Copy ${text}`}>{copied ? <><Icon name="check" />Copied</> : "Copy"}</button>
    </span>
  );
}

/** The key is typed here, handed to the system keychain, and never read back. */
function KeyForm({ provider: p, onDone }: { provider: AiProvider; onDone: () => void }) {
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const id = useId();
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await api.aiSetKey(p.id, key.trim());
      setKey("");
      await refreshProviders();
      onDone();
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
    }
  };
  return (
    <form className="view-form" onSubmit={save}>
      <label htmlFor={id}>API key for {p.name}</label>
      <div className="view-form-line">
        <span className="go-entry"><input id={id} type="password" autoFocus autoComplete="off" spellCheck={false} value={key} onChange={(e) => setKey(e.target.value)} aria-describedby={error ? `${id}-error` : undefined} aria-invalid={!!error} /></span>
        <button type="submit" className="go-btn go-btn-suggested" disabled={!key.trim() || busy}>{busy ? <><Icon name="spinner" />Checking…</> : "Save key"}</button>
        <button type="button" className="go-btn go-btn-flat" onClick={onDone}>Cancel</button>
      </div>
      {error && <p id={`${id}-error`} className="view-error" role="alert">{error}</p>}
      <p className="go-caption go-dim">
        Kept in the keychain of this computer, and not shown again. {p.name} may charge you for what the coach uses.
        {p.keyUrl && <> <button type="button" className="view-link" onClick={() => openLink(p.keyUrl!)}>Get a key</button></>}
      </p>
    </form>
  );
}

function AddressForm({ settings: s, onDone }: { settings: Settings; onDone: () => void }) {
  const [address, setAddress] = useState(s.ai.localUrl ?? "");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const id = useId();
  const save = async (e: FormEvent) => {
    e.preventDefault();
    const text = address.trim();
    if (text && !/^https?:\/\/[^\s/]+/i.test(text)) return setError("Start the address with http:// or https://");
    setBusy(true);
    await choose(s, { localUrl: text || null });
    await refreshProviders();
    onDone();
  };
  return (
    <form className="view-form" onSubmit={save}>
      <label htmlFor={id}>Address of the server</label>
      <div className="view-form-line">
        <span className="go-entry"><input id={id} type="text" inputMode="url" autoFocus spellCheck={false} autoComplete="off" placeholder="http://127.0.0.1:11434/v1" value={address} onChange={(e) => setAddress(e.target.value)} aria-describedby={error ? `${id}-error` : undefined} aria-invalid={!!error} /></span>
        <button type="submit" className="go-btn go-btn-suggested" disabled={busy}>{busy ? <><Icon name="spinner" />Checking…</> : "Save"}</button>
        <button type="button" className="go-btn go-btn-flat" onClick={onDone}>Cancel</button>
      </div>
      {error && <p id={`${id}-error`} className="view-error" role="alert">{error}</p>}
      <p className="go-caption go-dim">Any server that speaks the OpenAI format. Leave it empty to look for Ollama and LM Studio on this computer.</p>
    </form>
  );
}

function ProviderItem({ provider: p, settings: s }: { provider: AiProvider; settings: Settings }) {
  const [form, setForm] = useState<"key" | "address" | null>(null);
  const [removing, setRemoving] = useState(false);
  const plan = PLANS[p.id];
  const local = p.id === "local";
  const used = s.ai.provider === p.id;
  const icon: IconName = p.kind === "plan" ? "terminal" : local ? "cpu" : "key";
  const hasKey = p.kind === "key" && !local && p.state === "ready";
  const ending = p.keyHint?.replace(/^[.…•*]+/, "");
  const text = plan ? `Uses your ${p.id === "claude" ? "Claude" : "ChatGPT"} plan through ${plan.app}` : hasKey ? `Key saved in your system keychain${ending ? `, ends in ${ending}` : ""}` : p.detail ?? "API key, kept in your system keychain";
  return (
    <div className="view-provider">
      <Row title={p.name} text={text} icon={icon}>
        {p.state === "ready" && <Status kind="ok">{hasKey ? "Key saved" : "Connected"}</Status>}
        {p.state === "signedOut" && <Status kind="warn">Signed out</Status>}
        {p.state === "missing" && <span className="go-caption go-dim">{local ? "Not found" : "Not installed"}</span>}
        {p.state === "tooOld" && <Status kind="warn">Too old</Status>}
        {p.state === "noKey" && <button type="button" className="go-btn go-btn-small" aria-label={`Add a key for ${p.name}`} onClick={() => setForm("key")}>Add key</button>}
        {hasKey && <button type="button" className="go-btn go-btn-flat go-btn-small" aria-label={`Replace the key for ${p.name}`} onClick={() => setForm("key")}>Replace</button>}
        {hasKey && <button type="button" className="go-btn go-btn-flat go-btn-icon go-btn-small" aria-label={`Remove the key for ${p.name}`} title="Remove key" onClick={() => setRemoving(true)}><Icon name="trash" /></button>}
        {local && <button type="button" className="go-btn go-btn-flat go-btn-small" onClick={() => setForm("address")}>{s.ai.localUrl ? "Change" : "Set up"}</button>}
        {p.state === "ready" && <UseButton used={used} name={p.name} onUse={() => void choose(s, { provider: p.id, model: null })} />}
      </Row>
      {plan && p.state === "missing" && (
        <div className="view-under">
          <span>1. Install {plan.app}. <button type="button" className="view-link" onClick={() => openLink(plan.get)}>Open its website</button></span>
          <span>2. Run this in a terminal to sign in, then come back.</span>
          <Command text={plan.signIn} />
        </div>
      )}
      {plan && p.state === "tooOld" && <div className="view-under"><span>{p.detail}</span></div>}
      {plan && p.state === "signedOut" && (
        <div className="view-under"><span>Run this in a terminal to sign in, then come back.</span><Command text={plan.signIn} /></div>
      )}
      {form === "key" && <KeyForm provider={p} onDone={() => setForm(null)} />}
      {form === "address" && <AddressForm settings={s} onDone={() => setForm(null)} />}
      {removing && (
        <Confirm
          title={`Remove the key for ${p.name}?`} action="Remove key" text="It is deleted from the keychain of this computer. The key itself stays valid until you revoke it on the provider's website."
          onDo={async () => {
            await api.aiClearKey(p.id);
            await refreshProviders();
          }}
          onClose={() => setRemoving(false)}
        />
      )}
    </div>
  );
}

function UseButton({ used, name, onUse }: { used: boolean; name: string; onUse: () => void }) {
  return used
    ? <span className="view-used">In use</span>
    : <button type="button" className="go-btn go-btn-small" aria-label={`Use ${name}`} onClick={onUse}>Use</button>;
}

/** Reads again how things stand, also when the person comes back from the terminal. */
export function useFreshProviders() {
  const [checking, setChecking] = useState(true);
  const busy = useRef(false);
  const check = useRef(async () => {
    if (busy.current) return;
    busy.current = true;
    setChecking(true);
    await refreshProviders();
    busy.current = false;
    setChecking(false);
  }).current;
  useEffect(() => {
    void check();
    const again = () => void check();
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, [check]);
  return { checking, check };
}

export function ProviderList({ settings: s, end }: { settings: Settings; end?: ReactNode }) {
  const providers = useStore((st) => st.providers);
  return (
    <Group label="Models · put it into words" end={end}>
      {providers.map((p) => <ProviderItem key={p.id} provider={p} settings={s} />)}
      {providers.length === 0 && <Row title="Looking for models…" text="Asking the apps on this computer" />}
      <Row title="No model" text="Notes stay short and you cannot ask questions. Nothing is sent to a model" icon="x">
        <UseButton used={s.ai.provider === NO_MODEL} name="no model" onUse={() => void choose(s, { provider: NO_MODEL, model: null })} />
      </Row>
    </Group>
  );
}

export function ModelSelect({ settings: s }: { settings: Settings }) {
  const provider = useStore((st) => st.providers.find((p) => p.id === s.ai.provider));
  const id = useId();
  if (!provider || provider.state !== "ready") return null;
  // A plan or a local server has a model of its own choice; the others must be told.
  const mustChoose = provider.kind === "key" && provider.id !== "local";
  const { model } = s.ai;
  const known = provider.models.some((m) => m.id === model);
  return (
    <Row title="Model" text={mustChoose && !model ? "Choose one, or the coach cannot answer" : "Larger models explain better. Smaller ones answer sooner"} htmlFor={id}>
      <select id={id} className="go-select view-select" value={model ?? ""} onChange={(e) => void choose(s, { model: e.target.value || null })}>
        <option value="" disabled={mustChoose}>{mustChoose ? "Choose a model" : `Default of ${provider.name}`}</option>
        {model && !known && <option value={model}>{model}</option>}
        {provider.models.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
      </select>
    </Row>
  );
}

export function ModelsPage({ settings: s }: { settings: Settings }) {
  const { checking, check } = useFreshProviders();
  const provider = useStore((st) => st.providers.find((p) => p.id === s.ai.provider));
  const active = provider?.state === "ready";
  const home = provider?.id === "local" && !s.ai.localUrl;
  return (
    <>
      <h1 className="go-title-1">Models</h1>
      <ProviderList settings={s} end={<button type="button" className="go-btn go-btn-flat go-btn-small" disabled={checking} onClick={() => void check()}><Icon name={checking ? "spinner" : "retry"} />Check again</button>} />
      {active && (
        <Group label="How the coach uses it">
          <ModelSelect settings={s} />
          <SwitchRow title="Let the model reword the coach's notes" text="Same facts, smoother words. Asks the model once for each note" checked={s.ai.explainNotes} onChange={(explainNotes) => void choose(s, { explainNotes })} />
        </Group>
      )}
      <section className="go-note">
        <h2 className="go-title-3">Who decides what</h2>
        <p>The model never judges a move by itself. It gets the engine's numbers and what the rules find on the board, and explains those. General advice that it adds is marked <SourceChip kind="model" label="General Go advice" />.</p>
        <p className="go-dim">Without a model, playing, layers, mistakes and reviews still work, with shorter notes.</p>
      </section>
      <section className="go-note">
        <h2 className="go-title-3">What is sent to the model</h2>
        <p>{home ? "The model runs on this computer, so nothing below leaves it." : "Only when you ask a question, or when it rewords a note:"}</p>
        <ul className="view-sent">
          <li>Your question, and the last 4 questions with their answers</li>
          <li>The board, whose turn it is, your colour or that two people play each other here, and your level</li>
          <li>The last 16 moves with their marks, and the engine's facts about the position</li>
          <li>The coach's last 4 notes</li>
          <li>For a game from a file: the players' names and ranks, the date, the event and the result. Names you type for a game between two people are not sent</li>
          <li>What the model looks up in this game while it answers, such as an earlier move or a ladder</li>
        </ul>
        <p className="go-dim">To reword a note, only that note, the facts about the move and your level are sent. Comments in game files, your other games and files on this computer are never sent.</p>
      </section>
    </>
  );
}
