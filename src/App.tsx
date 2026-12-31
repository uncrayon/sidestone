import { lazy, Suspense, useEffect, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Dialog } from "./components/Dialog";
import { HeaderBar } from "./components/HeaderBar";
import { Icon, type IconName } from "./components/Icon";
import { LayersPopover } from "./components/LayersPopover";
import { importGames, MainMenu } from "./components/MainMenu";
import { OwnNews, UpdateButton, UpdateDialog, useNotice } from "./components/Update";
import { NewGame } from "./components/NewGame";
import { phaseName } from "./components/PositionPanel";
import { inTauri } from "./lib/backend";
import { dateText, isLive, resignText, resultText } from "./lib/board";
import { platform } from "./lib/platform";
import { go, gotoInGame, openGame, refreshProviders, refreshSettings, resign, set, showCoach, start, toast, tryAgain, useStore, type Screen } from "./lib/store";
import type { GameView as Game } from "./lib/types";
import GameView, { type Panes } from "./views/GameView";

const Library = lazy(() => import("./views/Library"));
const FindGames = lazy(() => import("./views/FindGames"));
const Settings = lazy(() => import("./views/Settings"));
const Review = lazy(() => import("./views/Review"));
const FirstRun = lazy(() => import("./views/FirstRun"));

function useMedia(query: string): boolean {
  const [on, setOn] = useState(() => matchMedia(query).matches);
  useEffect(() => {
    const list = matchMedia(query);
    const change = () => setOn(list.matches);
    list.addEventListener("change", change);
    return () => list.removeEventListener("change", change);
  }, [query]);
  return on;
}

/** Follows the system unless the person picked a style. */
function useTheme() {
  const wish = useStore((s) => s.settings?.theme) ?? localStorage.getItem("sidestone.theme") ?? "system";
  const [dark, setDark] = useState(() => matchMedia("(prefers-color-scheme: dark)").matches);
  const media = useMedia("(prefers-color-scheme: dark)");
  useEffect(() => setDark(media), [media]);
  useEffect(() => {
    if (!inTauri) return;
    // The webview does not always report the desktop's style, so the window is asked too.
    const win = getCurrentWindow();
    let off: (() => void) | undefined;
    win.theme().then((t) => t && setDark(t === "dark"), () => {});
    win.onThemeChanged(({ payload }) => setDark(payload === "dark")).then((stop) => (off = stop), () => {});
    return () => off?.();
  }, []);
  const theme = wish === "system" ? (dark ? "dark" : "light") : wish;
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    localStorage.setItem("sidestone.theme", wish);
  }, [theme, wish]);
}

/** Side panes remember whether they are open. In a narrow window the left one lies over the board and starts closed. */
function usePanes() {
  const narrow = useMedia("(max-width: 1100px)");
  const [sidebar, setSidebar] = useState(() => localStorage.getItem("sidestone.sidebar") !== "closed");
  const coach = useStore((s) => s.coachOpen);
  const [over, setOver] = useState(false);
  useEffect(() => setOver(false), [narrow]);
  const toggle = (pane: keyof Panes) => {
    if (pane === "coach") return showCoach(!coach);
    if (narrow) return setOver(!over);
    localStorage.setItem("sidestone.sidebar", sidebar ? "closed" : "open");
    setSidebar(!sidebar);
  };
  return { panes: { sidebar: narrow ? over : sidebar, coach }, toggle };
}

/** Whether the coach blamed a move while its pane was closed. */
function useUnread(game: Game | null, open: boolean): boolean {
  const blamed = game ? game.thread.filter((e) => e.kind === "note" && (e.note.verdict === "mistake" || e.note.verdict === "blunder")).map((e) => e.id).join() : "";
  const [read, setRead] = useState({ game: game?.id, blamed });
  // Only what is said while the game is open is news.
  if (read.game !== game?.id || (open && read.blamed !== blamed)) setRead({ game: game?.id, blamed });
  return !open && blamed.length > read.blamed.length;
}

function titles(screen: Screen, game: Game | null): [string, string] {
  const names = { library: "Library", find: "Find games", settings: "Settings", firstRun: "" };
  if (screen.name in names) return ["Sidestone", names[screen.name as keyof typeof names]];
  if (!game) return ["Sidestone", ""];
  const { info } = game;
  const title = `${info.black || "Black"} vs ${info.white || "White"}`;
  if (screen.name === "review") return [title, "Review"];
  const move = `Move ${game.moveNumber}`;
  const parts = isLive(game)
    ? [`${info.size}×${info.size}`, `Komi ${info.komi}`, move, game.facts && phaseName(game.facts.phase)]
    : [dateText(info.date), resultText(game.result ?? info.result), move];
  return [title, parts.filter(Boolean).join(" · ")];
}

const Flat = ({ icon, label, onClick }: { icon: IconName; label: string; onClick: () => void }) => (
  <button className="go-btn go-btn-flat" title={label} aria-label={label} onClick={onClick}><Icon name={icon} /><span className="wide">{label}</span></button>
);

export default function App() {
  const screen = useStore((s) => s.screen);
  const game = useStore((s) => s.game);
  const settings = useStore((s) => s.settings);
  const dialog = useStore((s) => s.dialog);
  const message = useStore((s) => s.toast);
  const news = useStore((s) => s.toastNews);
  const found = useStore((s) => s.update?.found);
  const newer = useNotice() !== null;
  const [open, setOpen] = useState<"menu" | "layers" | null>(null);
  const [settingsFrom, setSettingsFrom] = useState<Screen>({ name: "game" });
  const { panes, toggle } = usePanes();
  const unread = useUnread(game, panes.coach);
  useTheme();
  useEffect(start, []);

  useEffect(() => {
    setOpen(null);
    if (screen.name !== "settings") setSettingsFrom(screen);
  }, [screen]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || document.querySelector("dialog[open]")) return;
      const work = { n: () => set({ dialog: "newGame" }), l: () => go({ name: "library" }), o: () => void importGames(), ",": () => go({ name: "settings" }) }[e.key.toLowerCase()];
      if (!work) return;
      e.preventDefault();
      work();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const [title, subtitle] = titles(screen, game);
  const home = () => go({ name: "game" });
  const closeSettings = () => {
    void refreshSettings();
    void refreshProviders();
    go(settingsFrom);
  };
  const back: Partial<Record<Screen["name"], [string, () => void]>> = {
    library: ["Board", home], find: ["Library", () => go({ name: "library" })], review: ["Board", home], settings: ["Back", closeSettings],
  };
  const onGame = screen.name === "game";
  const paneButton = (pane: keyof Panes, icon: IconName, label: string, news = false) => (
    <button className={`go-btn go-btn-flat go-btn-icon${news ? " unread" : ""}`} aria-label={label} title={label} aria-pressed={!!game && panes[pane]} disabled={!game} onClick={() => toggle(pane)}><Icon name={icon} /></button>
  );
  const start_ = onGame ? (
    <>
      {paneButton("sidebar", "panel", "Position panel")}
      <Flat icon="plus" label="New game" onClick={() => set({ dialog: "newGame" })} />
      <Flat icon="library" label="Library" onClick={() => go({ name: "library" })} />
    </>
  ) : (
    back[screen.name] && <button className="go-btn go-btn-flat" onClick={back[screen.name]![1]}><Icon name="prev" />{back[screen.name]![0]}</button>
  );
  const anchor = (id: "menu" | "layers", icon: IconName, label: string, disabled = false, dot = false) => (
    <button className={`go-btn go-btn-flat go-btn-icon${dot ? " unread newer" : ""}`} data-anchor={id} aria-label={label} title={label} aria-haspopup={id === "menu" ? "menu" : "dialog"} aria-expanded={open === id} disabled={disabled} onClick={() => setOpen(open === id ? null : id)}><Icon name={icon} /></button>
  );
  const views: Record<Screen["name"], ReactNode> = {
    game: <GameView panes={panes} />,
    library: <Library onOpen={openGame} onFind={() => go({ name: "find" })} onNewGame={() => set({ dialog: "newGame" })} />,
    find: <FindGames onBack={() => go({ name: "library" })} onOpen={openGame} />,
    settings: <Settings section={screen.name === "settings" ? screen.section : undefined} onClose={closeSettings} />,
    review: <Review onBack={home} onGoto={(n) => { home(); void gotoInGame(n); }} onTry={(n) => { home(); void tryAgain(n); }} />,
    firstRun: <FirstRun onDone={() => { localStorage.setItem("sidestone.welcomed", "yes"); void refreshSettings(); void refreshProviders(); home(); }} />,
  };

  return (
    <div className="app" data-platform={platform} data-screen={screen.name}>
      <HeaderBar
        title={title} subtitle={subtitle} start={start_}
        end={<><UpdateButton />{onGame && anchor("layers", "layers", "Layers on the board", !game)}{onGame && paneButton("coach", "chat", unread ? "Coach, new note" : "Coach", unread)}{screen.name !== "firstRun" && anchor("menu", "menu", newer ? "Main menu, new version" : "Main menu", false, newer)}</>}
      />
      {open === "menu" && <MainMenu onClose={() => setOpen(null)} />}
      {open === "layers" && <LayersPopover onClose={() => setOpen(null)} />}
      <Suspense fallback={<div className="go-panes" />}>{views[screen.name]}</Suspense>
      {dialog === "newGame" && settings && <NewGame settings={settings} onClose={() => set({ dialog: null })} />}
      {dialog === "update" && found && <UpdateDialog found={found} />}
      {dialog === "whatsNew" && <OwnNews />}
      {dialog === "resign" && game && (
        <Dialog title="Resign this game?" width={400} onClose={() => set({ dialog: null })}>
          <h1 className="go-title-2">Resign this game?</h1>
          <p className="go-dim dialog-intro">{resignText(game)}</p>
          <div className="dialog-end">
            <button data-first className="go-btn go-btn-flat" onClick={() => set({ dialog: null })}>Play on</button>
            <button className="go-btn go-btn-destructive" onClick={() => { set({ dialog: null }); void resign(); }}>Resign</button>
          </div>
        </Dialog>
      )}
      <div className="toast-place" role="status">
        {message && <div className="toast"><span>{message}</span>{news && <button className="toast-more" onClick={() => { toast(null); set({ dialog: "whatsNew" }); }}>What’s new</button>}<button aria-label="Close" onClick={() => toast(null)}><Icon name="x" /></button></div>}
      </div>
    </div>
  );
}
