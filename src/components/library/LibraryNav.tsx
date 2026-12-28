import { Icon, type IconName } from "../Icon";
import { setPlace, type Counts, type Place } from "./place";

/** The shelves and collections at the left. `place` is null on "Find games", where none of them is open. */
export function LibraryNav({ counts, place, onPick }: { counts: Counts | null; place: Place | null; onPick?: () => void }) {
  const item = (name: string, icon: IconName, count: number | undefined, to: Pick<Place, "shelf" | "collection">) => (
    <button
      key={name} type="button" aria-current={place && place.shelf === to.shelf && place.collection === to.collection ? "true" : undefined}
      onClick={() => {
        setPlace(to);
        onPick?.();
      }}
    >
      <Icon name={icon} />
      <span className="go-ellipsis">{name}</span>
      {count !== undefined && <small>{count.toLocaleString("en")}</small>}
    </button>
  );
  return (
    <nav className="go-sidebar view-nav" aria-label="Library">
      <div className="go-nav">
        {item("All games", "library", counts?.all, { shelf: null, collection: null })}
        {item("My games", "user", counts?.local, { shelf: "local", collection: null })}
        {item("Downloaded", "dl", counts ? counts.all - counts.local : undefined, { shelf: "downloaded", collection: null })}
      </div>
      {!!counts?.collections.length && (
        <>
          <div className="go-group-label view-nav-label">Collections</div>
          <div className="go-nav">{counts.collections.map((c) => item(c.name, "folder", c.count, { shelf: null, collection: c.name }))}</div>
        </>
      )}
    </nav>
  );
}
