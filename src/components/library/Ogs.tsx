import { useEffect, useRef, useState, type FormEvent } from "react";
import { rankText, resultText } from "../../lib/board";
import { api, errorText } from "../../lib/backend";
import type { OgsGame, OgsPlayer } from "../../lib/types";
import { Icon } from "../Icon";
import { dateText, plural, sizeText } from "../settings/format";
import { Segments } from "../settings/parts";

/** A link to a game, or a game's number: both go straight to the import. Everything else is a player's name. */
export const isGameLink = (text: string) => /online-go\.com\/(game|demo)\b/i.test(text) || /^#?\d{6,12}$/.test(text.trim());

const SIZES = [{ value: null, name: "All sizes" }, ...[19, 13, 9].map((n) => ({ value: n, name: sizeText(n) }))];
type Said = { kind: "ok" | "bad"; text: string; open?: string };

/** Finished games from Online Go Server: by player, or by a pasted link. */
export function Ogs({ onOpen }: { onOpen: (id: string) => void }) {
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Said | null>(null);
  const [players, setPlayers] = useState<OgsPlayer[] | null>(null);
  const [player, setPlayer] = useState<OgsPlayer | null>(null);
  const [games, setGames] = useState<OgsGame[]>([]);
  const [page, setPage] = useState(0);
  const [more, setMore] = useState(false);
  const [size, setSize] = useState<number | null>(null);
  const [picked, setPicked] = useState<ReadonlySet<number>>(new Set());
  const [saving, setSaving] = useState<{ done: number; of: number } | null>(null);
  // Only the newest search may fill the list; leaving the page ends everything.
  const job = useRef(0);
  useEffect(() => () => void job.current++, []);

  const run = async (work: (current: () => boolean) => Promise<void>) => {
    const mine = ++job.current;
    const current = () => job.current === mine;
    setBusy(true);
    setSaid(null);
    try {
      await work(current);
    } catch (e) {
      if (current()) setSaid({ kind: "bad", text: errorText(e) });
    } finally {
      if (current()) setBusy(false);
    }
  };
  const load = async (p: OgsPlayer, n: number, current: () => boolean) => {
    const r = await api.ogsGames(p.id, n);
    if (!current()) return;
    setPlayer(p);
    setPage(n);
    setMore(r.more);
    // A game that ended meanwhile shifts the pages: the same game must not show twice.
    setGames((old) => (n === 1 ? r.games : [...old, ...r.games.filter((g) => !old.some((o) => o.id === g.id))]));
    if (n === 1) setPicked(new Set());
  };
  const search = (e: FormEvent) => {
    e.preventDefault();
    const query = text.trim();
    if (!query || saving) return;
    if (isGameLink(query)) {
      void run(async (current) => {
        const id = await api.ogsImport(query);
        if (!current()) return;
        setText("");
        setSaid({ kind: "ok", text: "The game is in your library.", open: id });
      });
      return;
    }
    void run(async (current) => {
      const found = await api.ogsPlayers(query);
      if (!current()) return;
      setPlayer(null);
      setGames([]);
      setPlayers(found);
      if (found.length === 1) await load(found[0], 1, current);
    });
  };
  const download = () => {
    const wanted = games.filter((g) => picked.has(g.id) && !g.inLibrary);
    void run(async (current) => {
      let done = 0;
      let last = "";
      const failed: string[] = [];
      setSaving({ done, of: wanted.length });
      for (const g of wanted) {
        try {
          last = await api.ogsImport(String(g.id));
          done++;
          if (!current()) return;
          setGames((old) => old.map((o) => (o.id === g.id ? { ...o, inLibrary: true } : o)));
          setPicked((old) => new Set([...old].filter((id) => id !== g.id)));
        } catch (e) {
          failed.push(errorText(e));
        }
        if (!current()) return;
        setSaving({ done: done + failed.length, of: wanted.length });
      }
      setSaving(null);
      setSaid(
        failed.length
          ? { kind: "bad", text: `${done ? `${plural(done, "game")} added. ` : ""}${plural(failed.length, "game")} could not be added: ${failed[0]}` }
          : { kind: "ok", text: `${plural(done, "game")} added to your library.`, open: done === 1 ? last : undefined },
      );
    });
  };
  const stop = () => {
    job.current++;
    setSaving(null);
    setBusy(false);
  };

  const shown = games.filter((g) => size === null || g.size === size);
  const chosen = games.filter((g) => picked.has(g.id) && !g.inLibrary).length;
  // With a list of games on screen it stands next to the button, where the person is looking.
  const notice = said && (
    <div className="view-notice" role={said.kind === "bad" ? "alert" : "status"}>
      <Icon name={said.kind === "ok" ? "check" : "warn"} className={said.kind === "ok" ? "view-ok" : "view-warn"} />
      <span className="go-spacer">{said.text}</span>
      {said.open && <button type="button" className="go-btn go-btn-small" onClick={() => onOpen(said.open!)}>Open</button>}
    </div>
  );
  return (
    <div className="view-stack">
      <form className="go-entry" role="search" onSubmit={search}>
        <Icon name="search" />
        <input type="text" value={text} onChange={(e) => setText(e.target.value)} placeholder="Player name, or paste a game link" aria-label="Player name or game link" spellCheck={false} autoComplete="off" />
        <button type="submit" className="go-btn go-btn-small" disabled={!text.trim() || busy}>{busy && !saving ? <><Icon name="spinner" />Wait…</> : isGameLink(text) ? "Import" : "Search"}</button>
      </form>
      {!player && notice}
      {players && !player && (
        players.length === 0
          ? <p className="go-dim">No player has this name. Check the spelling.</p>
          : (
            <div className="go-list">
              {players.map((p) => (
                <button key={p.id} type="button" className="go-row go-row-btn" disabled={busy} onClick={() => void run((current) => load(p, 1, current))}>
                  <Icon name="user" />
                  <span className="go-row-text"><b>{p.name}</b><small>{[rankText(p.rank), p.professional && "professional"].filter(Boolean).join(" · ")}</small></span>
                  <Icon name="next" />
                </button>
              ))}
            </div>
          )
      )}
      {player && (
        <>
          <div className="view-line">
            {players && players.length > 1 && <button type="button" className="go-btn go-btn-flat go-btn-icon go-btn-small" aria-label="Back to the list of players" title="Other players" onClick={() => setPlayer(null)}><Icon name="prev" /></button>}
            <b className="go-ellipsis go-spacer">Finished games of {player.name}</b>
            <Segments label="Board size" value={size} options={SIZES} onChange={setSize} />
          </div>
          {shown.length === 0 ? (
            <p className="go-dim">{games.length === 0 ? "This player has no finished games." : more ? "None of this size so far. Show more games, or choose another size." : "No finished games of this size."}</p>
          ) : (
            <div className="go-list">
              {shown.map((g) => (
                <label key={g.id} className="go-row view-pick">
                  <input
                    type="checkbox" checked={g.inLibrary || picked.has(g.id)} disabled={g.inLibrary || !!saving}
                    onChange={(e) => setPicked((old) => new Set(e.target.checked ? [...old, g.id] : [...old].filter((id) => id !== g.id)))}
                  />
                  <i className={`go-stone ${/^w/i.test(g.result) ? "go-stone-w" : /^b/i.test(g.result) ? "go-stone-b" : "view-no-stone"}`} aria-hidden="true" />
                  <span className="go-row-text">
                    <b>{resultText(g.result) || "No result"}</b>
                    <small>{[`${g.black} vs ${g.white}`, dateText(g.date), sizeText(g.size), g.handicap > 1 && `${g.handicap} stones`].filter(Boolean).join(" · ")}</small>
                  </span>
                  {g.inLibrary && <span className="go-status go-status-ok"><Icon name="check" />In library</span>}
                </label>
              ))}
            </div>
          )}
          <div className="view-line-actions">
            {notice}
            <div className="view-line">
              {more && <button type="button" className="go-btn go-btn-flat" disabled={busy} onClick={() => void run((current) => load(player, page + 1, current))}>Show more</button>}
              <span className="go-caption go-dim go-spacer" role="status">{saving ? `${saving.done} of ${saving.of} done` : chosen ? `${chosen} selected` : ""}</span>
              {saving
                ? <button type="button" className="go-btn" onClick={stop}>Stop</button>
                : <button type="button" className="go-btn go-btn-suggested" disabled={!chosen || busy} onClick={download}><Icon name="dl" />{chosen ? `Download ${plural(chosen, "game")}` : "Download"}</button>}
            </div>
          </div>
        </>
      )}
      <p className="view-why">
        <Icon name="clock" />
        <span><b>Games that are still being played cannot be imported.</b> Help from an engine during a game is cheating, and it is against the rules of Online Go Server. Come back when the game is over.</span>
      </p>
    </div>
  );
}
