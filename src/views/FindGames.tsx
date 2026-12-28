import { LibraryNav } from "../components/library/LibraryNav";
import { Ogs } from "../components/library/Ogs";
import { Packs } from "../components/library/Packs";
import { useCounts, useLibraryVersion } from "../components/library/place";
import "./views.css";

export default function FindGames({ onBack, onOpen }: { onBack: () => void; onOpen: (id: string) => void }) {
  const version = useLibraryVersion();
  const counts = useCounts(version);
  return (
    <div className="go-panes">
      <LibraryNav counts={counts} place={null} onPick={onBack} />
      <main className="view-main">
        <h1 className="go-title-1">Find games</h1>
        <p className="go-dim view-intro">Games are saved on this computer and analysed here. Only finished games can be downloaded.</p>
        <div className="view-columns">
          <section aria-labelledby="famous">
            <h2 id="famous" className="go-title-3">Famous games</h2>
            <Packs version={version} />
          </section>
          <section aria-labelledby="ogs">
            <h2 id="ogs" className="go-title-3">Online Go Server</h2>
            <p className="go-caption go-dim view-lead">Finished games of any player, yours too</p>
            <Ogs onOpen={onOpen} />
          </section>
        </div>
      </main>
    </div>
  );
}
