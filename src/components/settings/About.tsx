import { useState } from "react";
import { api, errorText } from "../../lib/backend";
import { saveSettings, set, useStore } from "../../lib/store";
import { VERSION } from "../../lib/whatsNew";
import { lookedText } from "./format";
import { Group, Row, Status, SwitchRow } from "./parts";

// The app carries the texts itself: they must be there without the internet. Each is read when it is opened.
const TEXTS = [
  { title: "Sidestone", says: "MIT licence", load: () => import("../../../LICENSE?raw") },
  { title: "Work of others", says: "KataGo and its networks, the game collections, fonts, icons and React", load: () => import("../../../THIRD-PARTY-NOTICES.md?raw") },
  { title: "The engine inside the app", says: "KataGo and what it is made of, in the apps for Mac and for Linux on ARM", load: () => import("../../../src-tauri/licences/engine.txt?raw") },
  { title: "Rust packages", says: "Every package in the app, with its licence text", load: () => import("../../../src-tauri/licences/rust-packages.txt?raw") },
];

export function About() {
  const [open, setOpen] = useState<{ title: string; text: string } | null>(null);
  const show = async ({ title, load }: (typeof TEXTS)[number]) => setOpen(open?.title === title ? null : { title, text: (await load()).default });
  return (
    <>
      <h1 className="go-title-1">About Sidestone</h1>
      <p className="go-dim">Version {VERSION}. A Go board with a coach beside it. The source is at github.com/uncrayon/sidestone.</p>
      <Updates />
      <Group label="Licences">
        {TEXTS.map((t) => (
          <Row key={t.title} title={t.title} text={t.says}>
            <button type="button" className="go-btn go-btn-small" aria-expanded={open?.title === t.title} aria-label={`${open?.title === t.title ? "Hide" : "Show"} the licence: ${t.title}`} onClick={() => void show(t)}>{open?.title === t.title ? "Hide" : "Show"}</button>
          </Row>
        ))}
      </Group>
      {open && <pre className="view-licence" tabIndex={0} aria-label={`Licence: ${open.title}`}>{open.text}</pre>}
    </>
  );
}

function Updates() {
  const update = useStore((s) => s.update);
  const on = useStore((s) => s.settings?.lookForUpdates ?? true);
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  const found = update?.found;
  const look = async () => {
    setBusy(true);
    setSaid(null);
    try {
      const now = await api.updateLook();
      set({ update: now });
      setSaid(now.found ? null : { ok: true, text: "You have the newest version." });
    } catch (e) {
      setSaid({ ok: false, text: errorText(e) });
    }
    setBusy(false);
  };
  return (
    <Group label="Updates">
      {found && (
        <Row title={`Version ${found.version} is ${found.ready ? "downloaded" : "available"}`} text={found.ready ? "Restart Sidestone from here to put it in place." : `You have ${VERSION}.`}>
          <button type="button" className="go-btn go-btn-small go-btn-suggested" onClick={() => set({ dialog: "update" })}>See what’s new</button>
        </Row>
      )}
      <Row title={`What version ${VERSION} brought`}>
        <button type="button" className="go-btn go-btn-small" onClick={() => set({ dialog: "whatsNew" })}>What’s new</button>
      </Row>
      <SwitchRow title="Look for new versions" text="Once a day Sidestone asks github.com which version is the newest. Like every website, GitHub sees your internet address. Nothing about you or your games is sent." checked={on} onChange={(lookForUpdates) => void saveSettings({ lookForUpdates })} />
      <Row title="Look now" text={<span role="status">{said ? <Status kind={said.ok ? "ok" : "warn"}>{said.text}</Status> : lookedText(update?.lookedAt ?? null)}</span>}>
        <button type="button" className="go-btn go-btn-small" disabled={busy} onClick={() => void look()}>{busy ? "Looking…" : "Look now"}</button>
      </Row>
    </Group>
  );
}
