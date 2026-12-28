import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { api, errorText, pickFolder, pickGameFiles } from "../lib/backend";
import type { LibraryGame, LibraryPage, Shelf } from "../lib/types";
import { Icon } from "../components/Icon";
import { Popover } from "../components/Popover";
import { gameTitle } from "../components/library/GameCard";
import { GameGrid, GameRow, layout, useWidth, type CardActions } from "../components/library/GameGrid";
import { ImportBanner } from "../components/library/ImportBanner";
import { useImport } from "../components/library/imports";
import { LibraryNav } from "../components/library/LibraryNav";
import { useGames } from "../components/library/pages";
import { setPlace, useCounts, useLibraryVersion, usePlace, type Place } from "../components/library/place";
import { plural, sizeText } from "../components/settings/format";
import { Confirm } from "../components/settings/parts";
import "./views.css";

interface Props { onOpen: (id: string) => void; onFind: () => void; onNewGame: () => void }

export default function Library({ onOpen, onFind, onNewGame }: Props) {
  const place = usePlace();
  const [text, setText] = useState(place.text);
  const [version, setVersion] = useState(0);
  const changes = useLibraryVersion() + version;
  const counts = useCounts(changes);
  const imports = useImport();
  const [menu, setMenu] = useState(false);
  const [selected, setSelected] = useState<ReadonlySet<string> | null>(null);
  const [deleting, setDeleting] = useState<{ ids: string[]; name: string } | null>(null);
  const scroller = useRef<HTMLElement>(null);
  const body = useRef<HTMLDivElement>(null);
  const width = useWidth(body);

  // The list follows the typing, a moment behind.
  useEffect(() => {
    if (text === place.text) return;
    const timer = setTimeout(() => setPlace({ text }), 150);
    return () => clearTimeout(timer);
  }, [text, place.text]);
  // A choice made on one shelf must not be deleted from another.
  useEffect(() => setSelected(null), [place]);
  const selecting = selected !== null;
  useEffect(() => {
    if (!selecting) return;
    const key = (e: KeyboardEvent) => e.key === "Escape" && !e.defaultPrevented && setSelected(null);
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [selecting]);

  const act: CardActions = {
    selected,
    onOpen: useCallback((g: LibraryGame) => onOpen(g.id), [onOpen]),
    onDelete: useCallback((g: LibraryGame) => setDeleting({ ids: [g.id], name: gameTitle(g) }), []),
    onSelect: useCallback((g: LibraryGame) => setSelected((old) => {
      const next = new Set(old);
      if (!next.delete(g.id)) next.add(g.id);
      return next;
    }), []),
  };
  const importFrom = (pick: () => Promise<string[]>) => {
    setMenu(false);
    void imports.run(pick);
  };
  const files = () => importFrom(pickGameFiles);
  const folder = () => importFrom(async () => [await pickFolder()].filter((p) => p !== null));
  const clear = () => {
    setText("");
    setPlace({ text: "", size: null });
  };

  const overview = place.shelf === null && place.collection === null;
  const filtered = place.text.trim() !== "" || place.size !== null;
  const title = place.collection ?? (place.shelf === "local" ? "My games" : place.shelf === "downloaded" ? "Downloaded" : "Library");
  return (
    <>
      <div className="go-panes">
        <LibraryNav counts={counts} place={place} />
        <main ref={scroller} className="view-main">
          <div ref={body}>
            <div className="view-toolbar">
              <h1 className="go-title-1 go-spacer go-ellipsis">{title}</h1>
              <label className="go-entry view-search">
                <Icon name="search" />
                <input type="search" value={text} onChange={(e) => setText(e.target.value)} placeholder="Player, event or year" aria-label="Search the library" spellCheck={false} />
              </label>
              <select className="go-select" aria-label="Board size" value={place.size ?? ""} onChange={(e) => setPlace({ size: Number(e.target.value) || null })}>
                <option value="">All sizes</option>
                {[19, 13, 9].map((n) => <option key={n} value={n}>{sizeText(n)}</option>)}
              </select>
              {!!counts?.all && <button type="button" className="go-btn go-btn-flat" onClick={() => setSelected(selecting ? null : new Set())}>{selecting ? "Cancel" : "Select"}</button>}
              <span className="view-anchor">
                <button type="button" className="go-btn" data-anchor="library-import" aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu(!menu)}><Icon name="file" />Import<Icon name="down" /></button>
                {menu && (
                  <Popover anchor="library-import" className="view-menu" label="Import" menu onClose={() => setMenu(false)}>
                    <button type="button" className="menu-item" role="menuitem" onClick={files}><Icon name="file" />SGF files…</button>
                    <button type="button" className="menu-item" role="menuitem" onClick={folder}><Icon name="folder" />A folder…</button>
                  </Popover>
                )}
              </span>
              <button type="button" className="go-btn go-btn-suggested" onClick={onFind}><Icon name="search" />Find games</button>
            </div>
            {selecting && (
              <div className="view-banner" role="status">
                <span className="go-spacer">{selected.size ? `${plural(selected.size, "game")} selected` : "Choose the games to delete"}</span>
                <button type="button" className="go-btn go-btn-destructive go-btn-small" disabled={!selected.size} onClick={() => setDeleting({ ids: [...selected], name: plural(selected.size, "game") })}><Icon name="trash" />Delete</button>
              </div>
            )}
            {imports.result && <ImportBanner result={imports.result} onClose={imports.dismiss} />}
            {width > 0 && (counts?.all === 0 ? (
              <Welcome onFind={onFind} onNewGame={onNewGame} onFiles={files} />
            ) : overview ? (
              <Overview place={place} version={changes} columns={layout(width).columns} act={act} filtered={filtered} onClear={clear} onNewGame={onNewGame} onFind={onFind} />
            ) : (
              <AllGames place={place} version={changes} width={width} scroller={scroller} act={act} filtered={filtered} onClear={clear} onNewGame={onNewGame} onFind={onFind} />
            ))}
          </div>
        </main>
        {imports.over && <div className="view-drop"><div className="go-popover"><Icon name="dl" /><b>Drop to import</b><span className="go-dim">SGF files or a folder</span></div></div>}
      </div>
      {deleting && (
        <Confirm
          title={`Delete ${deleting.name}?`} action="Delete" text={`${deleting.ids.length === 1 ? "The game and its analysis are" : "The games and their analysis are"} deleted from this computer. This cannot be undone.`}
          onDo={async () => {
            await api.libraryDelete(deleting.ids);
            setSelected(null);
            setVersion((v) => v + 1);
          }}
          onClose={() => setDeleting(null)}
        />
      )}
    </>
  );
}

function Welcome({ onFind, onNewGame, onFiles }: { onFind: () => void; onNewGame: () => void; onFiles: () => void }) {
  return (
    <div className="view-empty">
      <Icon name="library" />
      <h2 className="go-title-2">Your library is empty</h2>
      <p className="go-dim">Games you play are saved here. You can also bring your own SGF files, or download games of famous players. Drop files on this window to import them.</p>
      <div className="view-empty-actions">
        <button type="button" className="go-btn go-btn-suggested" onClick={onFind}><Icon name="search" />Find games</button>
        <button type="button" className="go-btn" onClick={onFiles}><Icon name="file" />Import SGF files</button>
        <button type="button" className="go-btn" onClick={onNewGame}><Icon name="plus" />Play a game</button>
      </div>
    </div>
  );
}

interface ListProps { place: Place; version: number; act: CardActions; filtered: boolean; onClear: () => void; onNewGame: () => void; onFind: () => void }

function Nothing({ shelf, filtered, onClear, onNewGame, onFind }: Pick<ListProps, "filtered" | "onClear" | "onNewGame" | "onFind"> & { shelf: Shelf | null }) {
  if (filtered) return <div className="view-notice"><span className="go-spacer">No games match. Try only a name or a year.</span><button type="button" className="go-btn go-btn-small" onClick={onClear}>Clear search</button></div>;
  if (shelf === "local") return <div className="view-notice"><span className="go-spacer">Games you play and SGF files you import appear here.</span><button type="button" className="go-btn go-btn-small" onClick={onNewGame}><Icon name="plus" />New game</button></div>;
  if (shelf === "downloaded") return <div className="view-notice"><span className="go-spacer">Download games of famous players, or your own games from Online Go Server.</span><button type="button" className="go-btn go-btn-small" onClick={onFind}><Icon name="search" />Find games</button></div>;
  return <div className="view-notice"><span>There are no games in this collection any more.</span></div>;
}
function Failed({ error, onRetry }: { error: string; onRetry: () => void }) {
  return <div className="view-notice" role="alert"><Icon name="warn" className="view-warn" /><span className="go-spacer">{error}</span><button type="button" className="go-btn go-btn-small" onClick={onRetry}>Try again</button></div>;
}

/** The first games of both shelves. */
function Overview({ place, version, columns, act, ...rest }: ListProps & { columns: number }) {
  const { text, size } = place;
  const [found, setFound] = useState<Record<Shelf, LibraryPage> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tries, setTries] = useState(0);
  useEffect(() => {
    let old = false;
    const read = (shelf: Shelf) => api.libraryList({ shelf, text, collection: null, size, offset: 0, limit: 12 });
    Promise.all([read("local"), read("downloaded")]).then(
      ([local, downloaded]) => {
        if (old) return;
        setFound({ local, downloaded });
        setError(null);
      },
      (e) => !old && setError(errorText(e)),
    );
    return () => void (old = true);
  }, [text, size, version, tries]);
  if (error) return <Failed error={error} onRetry={() => setTries((t) => t + 1)} />;
  if (!found) return null;
  if (rest.filtered && found.local.total + found.downloaded.total === 0) return <Nothing shelf={null} {...rest} />;
  return (["local", "downloaded"] as const).map((shelf) => {
    const { total, games } = found[shelf];
    if (rest.filtered && total === 0) return null;
    const name = shelf === "local" ? "My games" : "Downloaded";
    return (
      <section key={shelf} aria-label={name}>
        <div className="view-section-head">
          <h2 className="go-title-3 go-spacer">{name}</h2>
          {total > columns && <button type="button" className="go-btn go-btn-flat go-btn-small" onClick={() => setPlace({ shelf })}>Show all {total.toLocaleString("en")}</button>}
        </div>
        {total ? <GameRow games={games} columns={columns} {...act} /> : <Nothing shelf={shelf} {...rest} />}
      </section>
    );
  });
}

/** One shelf or collection, however long. */
function AllGames({ place, version, width, scroller, act, ...rest }: ListProps & { width: number; scroller: RefObject<HTMLElement | null> }) {
  const { cache, error, show, retry } = useGames(place, version);
  if (error) return <Failed error={error} onRetry={retry} />;
  if (!cache) return null;
  if (cache.total === 0) return <Nothing shelf={place.collection ? null : place.shelf} {...rest} />;
  return (
    <>
      <p className="go-caption go-dim view-count" role="status">{plural(cache.total, "game")}{rest.filtered ? " found" : ""}</p>
      <GameGrid cache={cache} scroller={scroller} width={width} show={show} {...act} />
    </>
  );
}
