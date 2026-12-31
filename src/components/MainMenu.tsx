import { useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, inTauri, pickGameFiles, pickSavePath } from "../lib/backend";
import { ctrl } from "../lib/platform";
import { go, openGame, saveSettings, set, toast, useStore } from "../lib/store";
import { Icon } from "./Icon";
import { Popover } from "./Popover";
import { useNotice } from "./Update";

const SHORTCUTS: [string, string][] = [
  ["← →", "One move back or forward"], ["↑ ↓", "Ten moves back or forward"], ["Home End", "First or last move"], ["Space", "Start or stop the replay"],
  ["H", "Next hint"], ["T", "Show or hide territory"], [`${ctrl}Z`, "Take back"], ["/", "Ask the coach"], ["Tab, arrows, Enter", "Play with the keyboard"],
  [`${ctrl}N`, "New game"], [`${ctrl}O`, "Import games"], [`${ctrl}L`, "Library"], [`${ctrl},`, "Settings"],
];

export async function importGames() {
  try {
    const paths = await pickGameFiles();
    if (!paths.length) return;
    const { added, skipped, ids } = await api.libraryImport(paths);
    const left = skipped.length ? ` ${skipped.length} left out: ${skipped[0].why}` : "";
    // One game was picked: show it, also when it was in the library already.
    if (ids.length === 1) {
      await openGame(ids[0]);
      if (added && left) toast(left.trim());
      return;
    }
    if (added) go({ name: "library" });
    toast(`${added} ${added === 1 ? "game" : "games"} added.${left}`);
  } catch (e) {
    toast(errorText(e));
  }
}

async function exportGame(name: string) {
  try {
    const path = await pickSavePath(name);
    if (path === null) return;
    toast(`Saved to ${await api.gameExport(path)}`);
  } catch (e) {
    toast(errorText(e));
  }
}

export function MainMenu({ onClose }: { onClose: () => void }) {
  const [keys, setKeys] = useState(false);
  const game = useStore((s) => s.game);
  const theme = useStore((s) => s.settings?.theme ?? "system");
  const act = (work: () => void) => () => {
    onClose();
    work();
  };
  const found = useStore((s) => s.update?.found);
  const newer = useNotice() !== null;
  const hasMoves = !!game && game.lineLength > 0;

  if (keys) {
    return (
      <Popover anchor="menu" className="menu shortcuts" label="Keyboard shortcuts" onClose={onClose}>
        <button className="menu-item" onClick={() => setKeys(false)}><Icon name="prev" /><b>Keyboard shortcuts</b></button>
        <dl>
          {SHORTCUTS.map(([key, says]) => (
            <div key={key}><dt>{says}</dt><dd><kbd>{key}</kbd></dd></div>
          ))}
        </dl>
      </Popover>
    );
  }
  return (
    <Popover anchor="menu" className="menu" label="Main menu" menu onClose={onClose}>
      <div className="theme-switch" role="group" aria-label="Style">
        {(["system", "light", "dark"] as const).map((t) => (
          <button key={t} className={t} aria-pressed={theme === t} aria-label={{ system: "Follow the system", light: "Light style", dark: "Dark style" }[t]} title={{ system: "Follow the system", light: "Light", dark: "Dark" }[t]} onClick={() => saveSettings({ theme: t })}>
            {t === "system" ? "" : "Aa"}
          </button>
        ))}
      </div>
      <div className="menu-sep" />
      {newer && found && (
        <>
          <button className="menu-item" role="menuitem" onClick={act(() => set({ dialog: "update" }))}><Icon name={found.ready ? "retry" : "gift"} /><b>{found.ready ? `Restart for version ${found.version}` : `Version ${found.version} is available`}</b></button>
          <div className="menu-sep" />
        </>
      )}
      <button className="menu-item" role="menuitem" onClick={act(() => set({ dialog: "newGame" }))}>New game…<kbd>{ctrl}N</kbd></button>
      <button className="menu-item" role="menuitem" onClick={act(() => go({ name: "library" }))}>Library<kbd>{ctrl}L</kbd></button>
      <button className="menu-item" role="menuitem" onClick={act(() => go({ name: "find" }))}>Find games</button>
      <button className="menu-item" role="menuitem" onClick={act(importGames)}>Import games…<kbd>{ctrl}O</kbd></button>
      <div className="menu-sep" />
      <button className="menu-item" role="menuitem" disabled={!hasMoves} onClick={act(() => go({ name: "review" }))}>Review this game</button>
      <button className="menu-item" role="menuitem" disabled={!hasMoves || game.saved} onClick={act(() => api.gameSave().then(() => toast("Saved to your library."), (e) => toast(errorText(e))))}>Save to library</button>
      <button className="menu-item" role="menuitem" disabled={!hasMoves} onClick={act(() => exportGame(`${game!.info.black} - ${game!.info.white}.sgf`.replace(/[\\/:*?"<>|]/g, "_")))}>Export as SGF…</button>
      <div className="menu-sep" />
      <button className="menu-item" role="menuitem" onClick={() => setKeys(true)}>Keyboard shortcuts</button>
      <button className="menu-item" role="menuitem" onClick={act(() => go({ name: "settings" }))}>Settings<kbd>{ctrl},</kbd></button>
      <button className="menu-item" role="menuitem" onClick={act(() => go({ name: "settings", section: "about" }))}>About and licences</button>
      {inTauri && <button className="menu-item" role="menuitem" onClick={act(() => void getCurrentWindow().close())}>Quit</button>}
    </Popover>
  );
}
