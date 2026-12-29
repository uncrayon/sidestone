import { useState } from "react";
import { version } from "../../../package.json";
import { Group, Row } from "./parts";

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
      <p className="go-dim">Version {version}. A Go board with a coach beside it. The source is at github.com/uncrayon/sidestone.</p>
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
