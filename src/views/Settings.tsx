import { useEffect, useRef, useState } from "react";
import { useStore } from "../lib/store";
import { Icon, type IconName } from "../components/Icon";
import { About } from "../components/settings/About";
import { Coaching } from "../components/settings/Coaching";
import { EnginePage } from "../components/settings/EnginePage";
import { Look } from "../components/settings/Look";
import { ModelsPage } from "../components/settings/ModelsPage";
import { useEscape } from "../components/settings/parts";
import "./views.css";

export type Section = "coaching" | "engine" | "models" | "look" | "about";
const SECTIONS: { id: Section; name: string; icon: IconName }[] = [
  { id: "coaching", name: "Coaching", icon: "bulb" },
  { id: "look", name: "Board and appearance", icon: "layers" },
  { id: "engine", name: "Engine", icon: "cpu" },
  { id: "models", name: "Models", icon: "chat" },
  { id: "about", name: "About and licences", icon: "scroll" },
];

const known = (id: string | undefined) => SECTIONS.find((s) => s.id === id)?.id;

export default function Settings({ section, onClose }: { section?: string; onClose: () => void }) {
  const [at, setAt] = useState<Section>(known(section) ?? "coaching");
  const settings = useStore((s) => s.settings);
  const engine = useStore((s) => s.engine);
  const main = useRef<HTMLElement>(null);
  useEffect(() => {
    const wanted = known(section);
    if (wanted) setAt(wanted);
  }, [section]);
  useEscape(onClose);
  useEffect(() => {
    main.current?.scrollTo(0, 0);
  }, [at]);
  return (
    <div className="go-panes">
      <nav className="go-sidebar view-nav" aria-label="Settings">
        <div className="go-nav">
          {SECTIONS.map((s) => <button key={s.id} type="button" aria-current={s.id === at ? "true" : undefined} onClick={() => setAt(s.id)}><Icon name={s.icon} />{s.name}</button>)}
        </div>
      </nav>
      <main ref={main} className="view-main view-page">
        <div className="view-narrow">
          {!settings ? <p className="go-dim" role="status">Loading settings…</p>
            : at === "coaching" ? <Coaching settings={settings} />
            : at === "look" ? <Look settings={settings} />
            : at === "engine" ? <EnginePage settings={settings} engine={engine} />
            : at === "models" ? <ModelsPage settings={settings} />
            : <About />}
        </div>
      </main>
    </div>
  );
}
