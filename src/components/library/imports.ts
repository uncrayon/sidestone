// Importing SGF files: from the file window, from a folder, or dropped on the window.
import { useCallback, useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { api, errorText, inTauri, type ImportResult } from "../../lib/backend";

export type ImportState = { state: "busy" } | { state: "failed"; error: string } | ({ state: "done" } & ImportResult);

export function useImport() {
  const [result, setResult] = useState<ImportState | null>(null);
  const [over, setOver] = useState(false);
  const run = useCallback(async (pick: () => Promise<string[]>) => {
    try {
      const paths = await pick();
      if (!paths.length) return;
      setResult({ state: "busy" });
      setResult({ state: "done", ...(await api.libraryImport(paths)) });
    } catch (e) {
      setResult({ state: "failed", error: errorText(e) });
    }
  }, []);
  useEffect(() => {
    if (!inTauri) return;
    let off: (() => void) | null = null;
    let gone = false;
    getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (payload.type === "enter") setOver(payload.paths.length > 0);
      else if (payload.type === "leave") setOver(false);
      else if (payload.type === "drop") {
        setOver(false);
        void run(async () => payload.paths);
      }
    }).then((stop) => (gone ? stop() : (off = stop)), () => {});
    return () => {
      gone = true;
      off?.();
    };
  }, [run]);
  return { result, over, run, dismiss: () => setResult(null) };
}
