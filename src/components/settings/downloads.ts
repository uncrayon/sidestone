// Downloads of game packs and engine parts. Kept outside the views, so that leaving a page and
// coming back shows how far a download is.
import { useSyncExternalStore } from "react";
import { api, errorText, on } from "../../lib/backend";
import type { DownloadProgress } from "../../lib/types";

export type Downloads = Readonly<Record<string, DownloadProgress>>;

let state: Downloads = {};
let listening = false;
const listeners = new Set<() => void>();
/** Stopped by the person: the command then fails, which is not an error to show. */
const stopped = new Set<string>();

function put(id: string, p: DownloadProgress | null) {
  const { [id]: _old, ...rest } = state;
  state = p ? { ...rest, [id]: p } : rest;
  listeners.forEach((l) => l());
}

/** Only running and failed downloads are kept: "done" shows in the list of what is installed. */
export function receive(p: DownloadProgress) {
  if (p.state === "running" && stopped.has(p.id)) return;
  put(p.id, p.state === "running" || p.state === "failed" ? p : null);
}

function subscribe(l: () => void) {
  if (!listening) {
    listening = true;
    on("download://progress", receive);
  }
  listeners.add(l);
  return () => void listeners.delete(l);
}
export const useDownloads = () => useSyncExternalStore(subscribe, () => state, () => state);

/** Whether it is there now. */
async function begin(id: string, bytes: number, run: (id: string) => Promise<void>): Promise<boolean> {
  if (state[id]?.state === "running") return false;
  stopped.delete(id);
  put(id, { id, done: 0, total: bytes || null, state: "running", error: null });
  try {
    await run(id);
    // Stop may come when the last byte is there already. Then nothing may follow from it.
    return !stopped.has(id);
  } catch (e) {
    put(id, stopped.has(id) ? null : { id, done: 0, total: null, state: "failed", error: errorText(e) });
    return false;
  }
}
export const downloadPack = (id: string, bytes: number) => begin(id, bytes, api.packDownload);
export const installAsset = (id: string, bytes: number) => begin(id, bytes, api.engineInstall);
/** Why a download failed. A person who stopped it knows. */
export const failure = (id: string) => (state[id]?.state === "failed" ? state[id].error : null);
/** Only one at a time, and the Rust side knows which. */
export const downloadUpdate = (bytes: number) => begin("update", bytes, api.updateDownload);

export async function stopDownload(id: string) {
  stopped.add(id);
  put(id, null);
  await api.downloadCancel(id);
}
export const forget = (id: string) => put(id, null);
