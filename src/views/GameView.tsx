import { useEffect, useMemo, useRef, useState } from "react";
import { api } from "../lib/backend";
import { Board } from "../components/Board";
import { Coach } from "../components/Coach";
import { PlayActions, PlayerBar, Problem } from "../components/PlayerBar";
import { gameTitle } from "../components/library/GameCard";
import { Icon } from "../components/Icon";
import { PositionPanel } from "../components/PositionPanel";
import { betweenGames, UpdateCard } from "../components/Update";
import { Transport, togglePlaying } from "../components/Transport";
import { boardBefore, colorName, costly, emptyBoard, isLive, mayPlay, other, playOut, resultText, shownLayers, stoneNumbers } from "../lib/board";
import { replayStep } from "../lib/replay";
import { FAR, get, go, hint as nextHint, openGame, play, saveGame, set, showCoach, step, undo, useStore, type AppState } from "../lib/store";
import type { GameView as Game, LibraryGame, Settings } from "../lib/types";

/** Keys belong to a text field, an open menu or a dialog before they belong to the game. */
export const isTyping = (t: EventTarget | null) => t instanceof Element && t.closest("input, textarea, select, dialog, .popover") !== null;

function useShortcuts() {
  useEffect(() => {
    let tabbed = false;
    const onPointer = () => (tabbed = false);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Tab") tabbed = true;
      const { game, playing, settings, hint } = get();
      if (!game || !settings || get().dialog || isTyping(e.target)) return;
      const mod = e.ctrlKey || e.metaKey;
      const jump = (by: number) => {
        if (playing) set({ playing: false });
        void step(by);
      };
      const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
      if (mod && key === "z" && !e.shiftKey && isLive(game)) void undo();
      else if (mod || e.altKey) return;
      else if (key === "ArrowLeft") jump(-1);
      else if (key === "ArrowRight") jump(1);
      else if (key === "ArrowUp") jump(-10);
      else if (key === "ArrowDown") jump(10);
      else if (key === "Home") jump(-FAR);
      else if (key === "End") jump(FAR);
      // A button reached with the keyboard keeps the space bar; one that was only clicked does not.
      else if (key === " " && !isLive(game) && !(tabbed && (e.target as Element).closest?.("button"))) void togglePlaying(game, playing);
      else if (key === "h") void nextHint();
      else if (key === "t") set({ territory: !shownLayers(game, settings, hint, get().territory).territory });
      else if (key === "Escape" && get().preview) set({ preview: null });
      else if (key === "/") {
        showCoach(true);
        requestAnimationFrame(() => document.getElementById("ask")?.focus());
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onPointer);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onPointer);
    };
  }, []);
}

/** Plays the moves of a finished game one by one, and stops where there is something to see. */
function useReplay(view: Game, settings: Settings, playing: boolean) {
  const from = useRef<{ node: number; arrived: boolean; since: number } | null>(null);
  const canCheck = useStore((s) => s.engine?.state === "ready" && s.engine.checkedAvailable !== false);
  const here = view.line[view.moveNumber - 1];
  useEffect(() => {
    if (!playing) {
      from.current = null;
      return;
    }
    if (from.current?.node !== view.node) from.current = { node: view.node, arrived: from.current !== null, since: Date.now() };
    const { arrived, since } = from.current;
    const next = replayStep({
      here, arrived, canCheck, atEnd: view.moveNumber >= view.lineLength, stopAtKeyMoves: settings.stopAtKeyMoves, seconds: settings.replaySeconds, shownFor: Date.now() - since,
    });
    if (next === "stop") {
      set({ playing: false });
      return;
    }
    const timer = setTimeout(() => void step(1), next);
    // Longer than the person asked for: say why.
    const wait = settings.replaySeconds * 1000 - (Date.now() - since);
    const say = next > wait ? setTimeout(() => set({ checking: true }), Math.max(0, wait)) : undefined;
    return () => {
      clearTimeout(timer);
      clearTimeout(say);
      if (get().checking) set({ checking: false });
    };
  }, [playing, view.node, view.moveNumber, view.lineLength, here?.key, here?.verdict, canCheck, settings.replaySeconds, settings.stopAtKeyMoves]);
}

/** One spoken line for each change, for people who cannot see the board. */
function useNews(view: Game): string {
  const old = useRef(view);
  const [news, setNews] = useState("");
  useEffect(() => {
    const before = old.current;
    old.current = view;
    if (before.id === view.id && before.node === view.node && before.ended === view.ended) return;
    if (view.ended && !before.ended && before.id === view.id) return setNews(`The game is over. ${resultText(view.result ?? "")}`);
    if (!view.lastMove) return setNews("Start of the game.");
    const who = colorName(other(view.toPlay));
    const taken = view.moveNumber === before.moveNumber + 1 ? view.captures.black + view.captures.white - before.captures.black - before.captures.white : 0;
    const captured = taken > 0 ? ` ${taken} ${taken === 1 ? "stone" : "stones"} captured.` : "";
    const turn = !isLive(view) || !mayPlay(view) ? "" : view.twoPeople ? ` ${colorName(view.toPlay)} to play.` : " Your turn.";
    setNews(`Move ${view.moveNumber}. ${view.lastMove === "pass" ? `${who} passed.` : `${who} played ${view.lastMove}.`}${captured}${turn}`);
  }, [view]);
  return news;
}

/** What a named point puts on the board: a line of play when the engine has one, or just a ring. */
function previewOf(view: Game, { preview, better, hint }: Pick<AppState, "preview" | "better" | "hint">, answersOpen: boolean) {
  if (!preview) return null;
  const { size } = view.info;
  const { point, moveNumber } = preview;
  const known = better[moveNumber];
  const line = view.line[moveNumber - 1];
  if (known?.point === point && line) {
    const base = boardBefore(view, moveNumber);
    if (base) return playOut(base, size, line.color, known.pv);
  }
  if (moveNumber === view.moveNumber) {
    const pv = hint?.point === point ? hint.pv : answersOpen ? view.analysis?.candidates.find((c) => c.point === point)?.pv : undefined;
    if (pv?.length) return playOut(view.board, size, view.toPlay, pv);
  }
  return { spot: point };
}

function Center({ view, settings }: { view: Game; settings: Settings }) {
  const hint = useStore((s) => s.hint);
  const better = useStore((s) => s.better);
  const preview = useStore((s) => s.preview);
  const peek = useStore((s) => s.territory);
  const live = isLive(view);
  const shown = shownLayers(view, settings, hint, peek);
  const { size } = view.info;
  const { layers } = settings;
  const news = useNews(view);

  const overlay = useMemo(() => previewOf(view, { preview, better, hint }, !live || shown.bestMoves), [view, preview, better, hint, live, shown.bestMoves]);
  const numbers = useMemo(() => (layers.moveNumbers ? stoneNumbers(view.line, view.moveNumber) : null), [layers.moveNumbers, view.line, view.moveNumber]);

  const ideas = useMemo(() => {
    const out = new Map<string, string>();
    if (shown.bestMoves) view.analysis?.candidates.filter((c) => c.point !== "pass").slice(0, 3).forEach((c, i) => out.set(c.point, String(i + 1)));
    else if (hint?.point) out.set(hint.point, "1");
    else for (const n of [view.moveNumber, view.moveNumber + 1, view.moveNumber - 1]) if (better[n]?.point && out.size === 0) out.set(better[n].point!, "1");
    return [...out].map(([point, label]) => ({ point, label }));
  }, [shown.bestMoves, view, hint, better]);

  const areas = shown.opportunities ? [...(view.facts?.opportunities ?? [])] : [];
  if (hint?.area && !areas.some((a) => a.center === hint.area!.center)) areas.push(hint.area);
  const quiet = live && settings.coach === "quiet";
  const { mistakes, chance } = quiet || !layers.mistakes ? { mistakes: [], chance: null } : costly(view);

  const looking = live && !view.variation && view.moveNumber < view.lineLength;
  const canPlay = live ? !looking && mayPlay(view) : true;
  const last = view.lastMove && view.lastMove !== "pass" ? view.lastMove : null;
  const label = `Board, ${size}×${size}. Move ${view.moveNumber}${view.lastMove ? `, ${colorName(other(view.toPlay))} ${view.lastMove}` : ""}.`;

  const top = view.you === "white" ? "black" : "white";
  const line = overlay && "board" in overlay ? overlay : null;
  return (
    <main className="go-canvas" aria-label="Board">
      <div className="stage" data-kind={live ? "play" : "replay"}>
        <PlayerBar view={view} color={top} />
        <Problem view={view} />
        {betweenGames(view) && <UpdateCard />}
        {line ? (
          <Board keyboard board={line.board} size={size} label={`${label} Showing a possible continuation.`} numbers={line.numbers} coordinates={layers.coordinates} className="previewing" />
        ) : (
          <Board
            board={view.board} size={size} label={label} lastMove={last} coordinates={layers.coordinates} koPoint={view.koPoint} toPlay={view.toPlay} numbers={numbers}
            ownership={shown.territory ? view.analysis?.ownership : null} areas={areas} ideas={ideas}
            danger={shown.danger && !quiet ? view.facts?.groups.filter((g) => g.status === "atari" || g.status === "weak") : undefined}
            mistakes={mistakes} chance={chance} keyboard spot={overlay && "spot" in overlay ? overlay.spot : null}
            onPlay={canPlay ? play : undefined} waits={view.twoPeople ? "once you are back at the last move" : undefined}
          />
        )}
        <div className="under">
          <PlayerBar view={view} color={other(top)}>{live && <PlayActions view={view} territory={shown.territory} />}</PlayerBar>
          {!live && <Transport view={view} />}
        </div>
        {view.removed && (
          <div className="stage-line" role="status"><Icon name="alert" /><span>This game was deleted from the library. It is no longer saved.</span><button className="go-btn go-btn-small" onClick={saveGame}>Save it again</button></div>
        )}
      </div>
      <p className="sr-only" aria-live="polite">{news}</p>
    </main>
  );
}

/** Nothing is open: go on with the last game, or start one. */
function Welcome() {
  const [last, setLast] = useState<LibraryGame | null>(null);
  useEffect(() => {
    let old = false;
    api.libraryList({ shelf: "local", text: "", collection: null, size: null, offset: 0, limit: 30 }).then(
      ({ games }) => !old && setLast(games.find((g) => g.unfinished) ?? null),
      () => {}, // The library itself shows what went wrong.
    );
    return () => void (old = true);
  }, []);
  return (
    <div className="welcome">
      {last && <button className="go-btn go-btn-suggested" title={gameTitle(last)} onClick={() => openGame(last.id)}>Continue your game, move {last.moves}</button>}
      <button className={`go-btn ${last ? "" : "go-btn-suggested"}`} onClick={() => set({ dialog: "newGame" })}>New game</button>
      <button className="go-btn" onClick={() => go({ name: "library" })}>Open the library</button>
    </div>
  );
}

export interface Panes { sidebar: boolean; coach: boolean }

export default function GameView({ panes }: { panes: Panes }) {
  const view = useStore((s) => s.game);
  const settings = useStore((s) => s.settings);
  const playing = useStore((s) => s.playing);
  const hint = useStore((s) => s.hint);
  const peek = useStore((s) => s.territory);
  useShortcuts();

  if (!settings) return <div className="go-panes" />;
  if (!view) {
    return (
      <div className="go-panes">
        <main className="go-canvas" aria-label="Board">
          <div className="stage" data-kind="empty">
            <UpdateCard />
            <Board board={emptyBoard(19)} size={19} label="Empty board" />
            <Welcome />
          </div>
        </main>
      </div>
    );
  }
  const shown = shownLayers(view, settings, hint, peek);
  return (
    <div className="go-panes">
      <Replay view={view} settings={settings} playing={playing} />
      {panes.sidebar && (
        <nav className="go-sidebar" aria-label="Position">
          <PositionPanel view={view} shown={shown} quiet={isLive(view) && settings.coach === "quiet"} />
        </nav>
      )}
      <Center view={view} settings={settings} />
      {panes.coach && <Coach view={view} mode={settings.coach} />}
    </div>
  );
}
function Replay(p: { view: Game; settings: Settings; playing: boolean }) {
  useReplay(p.view, p.settings, p.playing);
  return null;
}
