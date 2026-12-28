import { useState } from "react";
import { isLive } from "../lib/board";
import { saveSettings } from "../lib/store";
import type { CoachMode, GameView } from "../lib/types";
import { Composer } from "./Composer";
import { Icon } from "./Icon";
import { Popover } from "./Popover";
import { Thread } from "./Thread";

const MODES: [CoachMode, play: string, record: string][] = [
  ["quiet", "Quiet", "No comments"], ["mistakes", "Notes on mistakes", "Comment on key moves"], ["guided", "Guided, areas and more notes", "Comment on every move"],
];

export function Coach({ view, mode }: { view: GameView; mode: CoachMode }) {
  const [open, setOpen] = useState(false);
  const name = (m: (typeof MODES)[number]) => (isLive(view) ? m[1] : m[2]);
  return (
    <aside className="go-coach" aria-label="Coach">
      <div className="go-pane-head">
        <h2 className="go-spacer pane-title">Coach</h2>
        <button className="go-btn go-btn-flat go-btn-small" data-anchor="coach" aria-haspopup="menu" aria-expanded={open} title="How much the coach says" onClick={() => setOpen(!open)}>
          {name(MODES.find(([id]) => id === mode)!).split(",")[0]}<Icon name="down" />
        </button>
        {open && (
          <Popover anchor="coach" className="menu coach-menu" label="How much the coach says" menu onClose={() => setOpen(false)}>
            {MODES.map((m) => (
              <button key={m[0]} className="menu-item" role="menuitemradio" aria-checked={m[0] === mode} onClick={() => { void saveSettings({ coach: m[0] }); setOpen(false); }}>
                {name(m)}{m[0] === mode && <Icon name="check" />}
              </button>
            ))}
          </Popover>
        )}
      </div>
      <Thread view={view} mode={mode} />
      <Composer view={view} />
    </aside>
  );
}
