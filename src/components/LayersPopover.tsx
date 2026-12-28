import { isLive } from "../lib/board";
import { saveSettings, useStore } from "../lib/store";
import type { Layers } from "../lib/types";
import { Popover } from "./Popover";

const ROWS: [keyof Layers, string, string][] = [
  ["territory", "Territory", "Bigger squares are more certain"], ["opportunities", "Opportunities", "Areas, not exact moves"], ["danger", "Groups in danger", "Atari and weak groups"],
  ["bestMoves", "Best moves", "Gives the answer away"], ["mistakes", "Mistakes", "Marks the stone that lost points"], ["moveNumbers", "Move numbers", ""], ["coordinates", "Coordinates", ""],
];

export function LayersPopover({ onClose }: { onClose: () => void }) {
  const settings = useStore((s) => s.settings);
  const live = useStore((s) => !!s.game && isLive(s.game));
  if (!settings) return null;
  const { layers, layersWhilePlaying: when } = settings;
  return (
    <Popover anchor="layers" className="layers" label="Layers on the board" onClose={onClose}>
      <b className="layers-title">Layers on the board</b>
      {ROWS.map(([id, name, says]) => (
        <label key={id} className="go-row">
          <span className="go-row-text"><span>{name}</span>{says && <small>{says}</small>}</span>
          <input className="go-switch" type="checkbox" role="switch" checked={layers[id]} onChange={(e) => saveSettings({ layers: { ...layers, [id]: e.target.checked } })} />
        </label>
      ))}
      {live && <div className="layers-when">
        <span className="go-spacer go-caption go-dim">While playing, show them</span>
        <span className="go-seg" role="group" aria-label="When to show them">
          <button aria-pressed={when === "hint"} onClick={() => saveSettings({ layersWhilePlaying: "hint" })}>After a hint</button>
          <button aria-pressed={when === "always"} onClick={() => saveSettings({ layersWhilePlaying: "always" })}>Always</button>
        </span>
      </div>}
    </Popover>
  );
}
