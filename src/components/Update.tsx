import { useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, errorText, inTauri } from "../lib/backend";
import { isLive } from "../lib/board";
import { go, putOff, refreshUpdate, set, toast, useStore } from "../lib/store";
import { platform } from "../lib/platform";
import type { GameView, UpdateFound } from "../lib/types";
import { notice } from "../lib/update";
import { ownNews, readNews, VERSION, type NewsPart } from "../lib/whatsNew";
import { Dialog } from "./Dialog";
import { Icon } from "./Icon";
import { downloadUpdate, failure, stopDownload, useDownloads } from "./settings/downloads";
import { bytesText } from "./settings/format";

const UPDATE = "update";
const open = (url: string) => {
  if (inTauri) void openUrl(url).catch((e) => toast(errorText(e)));
};

export function useNotice() {
  const update = useStore((s) => s.update);
  const settings = useStore((s) => s.settings);
  const off = useStore((s) => s.putOff);
  return notice(update, settings, off);
}

/** Nobody plays: no game is open, or the one that was played here is over. */
export const betweenGames = (game: GameView | null) => !game || (game.kind === "play" && game.ended);

/** Between games: on the empty board, and under a game that is over. */
export function UpdateCard() {
  const found = useStore((s) => s.update?.found);
  if (useNotice() !== "loud" || !found) return null;
  return (
    <div className="stage-line update-card" role="status">
      <Icon name="gift" />
      <span><b>{found.ready ? `Sidestone ${found.version} is ready.` : `Sidestone ${found.version} is here.`}</b> {found.ready ? "It only needs a restart." : `You have ${VERSION}.`}</span>
      {!found.ready && <button className="go-btn go-btn-flat" onClick={() => putOff(found.version, false)}>Later</button>}
      <button className="go-btn go-btn-suggested" onClick={() => set({ dialog: "update" })}>{found.ready ? "Restart to update" : "See what’s new"}</button>
    </div>
  );
}

/** Everywhere else, the board during a game included. It says so once and never opens anything by itself. */
export function UpdateButton() {
  const game = useStore((s) => s.game);
  const screen = useStore((s) => s.screen);
  const found = useStore((s) => s.update?.found);
  const { [UPDATE]: progress } = useDownloads();
  const loud = useNotice() === "loud";
  if (!found || screen.name === "firstRun") return null;
  const running = progress?.state === "running";
  const card = screen.name === "game" && betweenGames(game);
  if (!running && (!loud || card)) return null;
  const share = running && progress.total ? Math.floor((progress.done / progress.total) * 100) : null;
  return (
    <button className="go-btn go-btn-flat update-button" title={`Sidestone ${found.version}: what’s new`} onClick={() => set({ dialog: "update" })}>
      <Icon name={found.ready ? "retry" : "dl"} />{running ? (share === null ? "Downloading" : <span className="go-num">{share}%</span>) : found.ready ? "Restart to update" : "Update"}
    </button>
  );
}

export function News({ parts }: { parts: NewsPart[] }) {
  return (
    <div className="news" tabIndex={0} aria-label="What’s new">
      {parts.map((p) => (
        <section key={p.title}>
          <h2 className="go-group-label">{p.title}</h2>
          <ul>{p.items.map((i, n) => <li key={n}>{i.lead && <b>{i.lead} </b>}{i.text}</li>)}</ul>
        </section>
      ))}
    </div>
  );
}

/** What the newer version brings, and the one way to get it that fits this computer. */
export function UpdateDialog({ found }: { found: UpdateFound }) {
  const { [UPDATE]: progress } = useDownloads();
  const game = useStore((s) => s.game);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const close = () => set({ dialog: null });
  // Closed while it downloads: then the app must not restart in the middle of something else.
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => void (here.current = false);
  }, []);
  const playing = !!game && isLive(game) && game.lineLength > 0;
  // Everything else is saved before the restart.
  const lost = !game || !game.lineLength || !found.byItself ? null
    : game.removed ? "This game was deleted from the library. Save it again first, or it is gone."
    : game.kind === "record" && !game.saved ? "Moves you tried in this record are only kept if you save it to the library first." : null;
  const running = progress?.state === "running";
  const problem = error ?? (progress?.state === "failed" ? progress.error : null);
  const share = running && progress.total ? Math.min(1, progress.done / progress.total) : null;

  const install = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.updateInstall();
      // The window goes any moment now.
    } catch (e) {
      setError(errorText(e));
      setBusy(false);
      void refreshUpdate().catch(() => {});
    }
  };
  const fetchIt = async (thenInstall: boolean) => {
    setError(null);
    if (!thenInstall) close();
    const there = await downloadUpdate(found.file?.bytes ?? 0);
    if (there && thenInstall && here.current) await install();
    else if (!there && !here.current && failure(UPDATE)) toast(`Sidestone ${found.version} was not downloaded. ${failure(UPDATE)}`);
  };
  const parts = readNews(found.notes);
  // The button that had the focus may be gone.
  const end = useRef<HTMLDivElement>(null);
  // Stop comes where the button to start was. The second click of a double click is not meant for it.
  const swapped = useRef(0);
  const was = useRef(running);
  useEffect(() => {
    if (was.current !== running) swapped.current = Date.now();
    was.current = running;
  }, [running]);
  const meant = (act: () => void) => () => { if (Date.now() - swapped.current > 500) act(); };
  useEffect(() => {
    if (document.activeElement === document.body) (end.current?.querySelector<HTMLElement>("[data-first]") ?? end.current)?.focus();
  }, [running, busy, problem]);
  return (
    <Dialog title={`What’s new in Sidestone ${found.version}`} width={540} onClose={busy ? () => {} : close}>
      <h1 className="go-title-2">What’s new in Sidestone {found.version}</h1>
      <p className="go-dim dialog-intro">You have {VERSION}. Your games, notes and settings stay.</p>
      {parts.length > 0 && <News parts={parts} />}
      <button className="view-link" onClick={() => open(found.page)}>Read all about it on github.com</button>
      <div className="update-how" role="status">
        {running ? (
          <>
            <span className="go-progress" role="progressbar" aria-label={`Downloading Sidestone ${found.version}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={share === null ? undefined : Math.round(share * 100)}><span style={{ width: `${(share ?? 0) * 100}%` }} /></span>
            <small className="go-dim">Downloading, {bytesText(progress.done)}{progress.total ? ` of ${bytesText(progress.total)}` : ""}. You can close this and play on.</small>
          </>
        ) : problem ? (
          <p className="view-error" role="alert">{problem}</p>
        ) : (
          <p className="go-dim">{busy ? "Putting it in place…" : how(found, playing && !lost)}{!busy && lost && ` ${lost}`}</p>
        )}
      </div>
      <div ref={end} tabIndex={-1} className="dialog-end">
        {!running && !busy && !found.ready && <button className="go-btn go-btn-flat" onClick={() => putOff(found.version, true)}>Skip this version</button>}
        <span className="go-spacer" />
        {running ? (
          <button data-first className="go-btn" onClick={meant(() => void stopDownload(UPDATE))}>Stop</button>
        ) : !busy && (
          <>
            {!found.ready && <button className="go-btn go-btn-flat" onClick={() => putOff(found.version, false)}>Later</button>}
            {found.ready && <button className="go-btn go-btn-flat" onClick={close}>Not yet</button>}
            {found.byItself && !problem && !found.ready && playing && <button className="go-btn" onClick={() => void fetchIt(false)}>After this game</button>}
            {(!found.byItself || problem || (found.ready && platform === "windows")) && (
              <button data-first={!found.byItself || undefined} className={`go-btn ${found.byItself ? "" : "go-btn-suggested"}`} onClick={() => { open(found.file?.url ?? found.page); if (!found.byItself) close(); }}><Icon name="dl" />{!found.file ? "Open the download page" : found.byItself ? "Download by hand" : "Download"}</button>
            )}
            {found.byItself && <button data-first className="go-btn go-btn-suggested" onClick={meant(() => void (found.ready ? install() : fetchIt(true)))}>{found.ready ? "Restart now" : problem ? "Try again" : "Update and restart"}</button>}
          </>
        )}
      </div>
    </Dialog>
  );
}
function how({ byItself, ready, file }: UpdateFound, playing: boolean): string {
  const back = playing ? " This game is saved, and you go on where you are." : "";
  if (ready) return `It is downloaded. Sidestone closes and opens again.${platform === "windows" ? " Windows may ask for permission first. If it is refused, Sidestone stays closed and you keep this version." : ""}${back}`;
  if (byItself) return `Downloads ${file ? bytesText(file.bytes) : "the new version"} from github.com, then Sidestone closes and opens again.${back}`;
  return file ? `${file.name}, ${bytesText(file.bytes)} from github.com. Your browser downloads it. Install it over the old one.` : "Take the file for your computer and install it over the old one.";
}

/** What this version brought: after an update, and whenever someone asks. */
export function OwnNews() {
  const [parts, setParts] = useState<NewsPart[] | null>(null);
  useEffect(() => void ownNews().then(setParts, () => setParts([])), []);
  const close = () => set({ dialog: null });
  return (
    <Dialog title={`What’s new in Sidestone ${VERSION}`} width={540} onClose={close}>
      <h1 className="go-title-2">What’s new in Sidestone {VERSION}</h1>
      <p className="go-dim dialog-intro">This is the version you have.</p>
      {parts && (parts.length ? <News parts={parts} /> : <p>There are no notes for this version.</p>)}
      <div className="dialog-end">
        <button className="go-btn go-btn-flat" onClick={() => go({ name: "settings", section: "about" })}>About Sidestone</button>
        <button data-first className="go-btn go-btn-suggested" onClick={close}>Good</button>
      </div>
    </Dialog>
  );
}
