import { Icon } from "../Icon";
import { plural } from "../settings/format";
import type { ImportState } from "./imports";

const baseName = (path: string) => path.split(/[\\/]/).pop() || path;

/** Says what an import did, and why a file was left out. */
export function ImportBanner({ result, onClose }: { result: ImportState; onClose: () => void }) {
  if (result.state === "busy") {
    return <div className="view-banner" role="status"><Icon name="spinner" /><b className="go-spacer">Importing games…</b></div>;
  }
  if (result.state === "failed") {
    return (
      <div className="view-banner" role="alert">
        <Icon name="warn" className="view-warn" /><span className="go-spacer"><b>The import did not work</b><br />{result.error}</span>
        <button type="button" className="go-btn go-btn-flat go-btn-icon go-btn-small" aria-label="Close" onClick={onClose}><Icon name="x" /></button>
      </div>
    );
  }
  const { added, skipped } = result;
  return (
    <div className="view-banner" role="status">
      <Icon name={skipped.length ? "warn" : "check"} className={skipped.length ? "view-warn" : "view-ok"} />
      <div className="go-spacer">
        <b>{added ? `${plural(added, "game")} added` : "No games added"}</b>
        {skipped.length > 0 && (
          <details>
            <summary>{plural(skipped.length, "file")} left out</summary>
            <ul>{skipped.slice(0, 50).map((s, i) => <li key={i}><b>{baseName(s.file)}</b> {s.why}</li>)}</ul>
            {skipped.length > 50 && <p>And {skipped.length - 50} more.</p>}
          </details>
        )}
      </div>
      <button type="button" className="go-btn go-btn-flat go-btn-icon go-btn-small" aria-label="Close" onClick={onClose}><Icon name="x" /></button>
    </div>
  );
}
