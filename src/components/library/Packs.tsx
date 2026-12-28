import { useEffect, useState } from "react";
import { api, errorText } from "../../lib/backend";
import type { Pack } from "../../lib/types";
import { Icon } from "../Icon";
import { downloadPack, useDownloads } from "../settings/downloads";
import { bytesText, plural } from "../settings/format";
import { Confirm, DownloadRow, Status } from "../settings/parts";

/** Collections of famous games, listed by where they come from and under which terms. */
export function Packs({ version }: { version: number }) {
  const [packs, setPacks] = useState<Pack[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<Pack | null>(null);
  const [tries, setTries] = useState(0);
  const downloads = useDownloads();
  // Read again when a download ends, whether or not games were added.
  const running = Object.keys(downloads).sort().join();
  useEffect(() => {
    let old = false;
    api.packsList().then(
      (list) => {
        if (old) return;
        setPacks(list);
        setError(null);
      },
      (e) => !old && setError(errorText(e)),
    );
    return () => void (old = true);
  }, [version, running, tries]);

  if (error) return <div className="view-notice" role="alert"><Icon name="warn" className="view-warn" /><span className="go-spacer">{error}</span><button type="button" className="go-btn go-btn-small" onClick={() => setTries((t) => t + 1)}>Try again</button></div>;
  if (!packs) return <p className="go-dim" role="status">Loading the list…</p>;

  const origins = new Map<string, Pack[]>();
  for (const p of packs) {
    const origin = `From ${p.source}. ${p.terms}`;
    origins.set(origin, [...(origins.get(origin) ?? []), p]);
  }
  return (
    <>
      {[...origins].map(([origin, list]) => (
        <div key={origin} className="view-stack">
          <p className="go-caption go-dim view-lead">{origin}</p>
          <div className="go-list">
            {list.map((p) => (
              <DownloadRow
                key={p.id} title={p.name} progress={downloads[p.id]} onRetry={() => void downloadPack(p.id, p.bytes)}
                text={[p.games !== null && plural(p.games, "game"), p.text, bytesText(p.bytes)].filter(Boolean).join(" · ")}
              >
                {p.installed ? (
                  <>
                    <Status kind="ok">In library</Status>
                    <button type="button" className="go-btn go-btn-flat go-btn-icon go-btn-small" aria-label={`Remove ${p.name}`} title="Remove" onClick={() => setRemoving(p)}><Icon name="trash" /></button>
                  </>
                ) : (
                  <button type="button" className="go-btn go-btn-small" aria-label={`Download ${p.name}`} onClick={() => void downloadPack(p.id, p.bytes)}><Icon name="dl" />Download</button>
                )}
              </DownloadRow>
            ))}
          </div>
        </div>
      ))}
      {removing && (
        <Confirm
          title={`Remove ${removing.name}?`} action="Remove" text="Its games are deleted from this computer. You can download them again later."
          onDo={async () => {
            await api.packRemove(removing.id);
            setTries((t) => t + 1);
          }}
          onClose={() => setRemoving(null)}
        />
      )}
    </>
  );
}
