import { getCurrentWindow } from "@tauri-apps/api/window";
import { platform } from "../lib/platform";
import { Icon } from "./Icon";

/** Window buttons drawn by the app on Linux and Windows. macOS draws its own; a plain browser has none. */
export function WindowControls() {
  if (platform !== "linux" && platform !== "windows") return null;
  const win = getCurrentWindow();
  return (
    <span className={platform === "linux" ? "go-wc" : "wc-win"}>
      <button aria-label="Minimize" onClick={() => win.minimize()}><Icon name="min" /></button>
      <button aria-label="Maximize" onClick={() => win.toggleMaximize()}><Icon name="max" /></button>
      <button className="close" aria-label="Close" onClick={() => win.close()}><Icon name="x" /></button>
    </span>
  );
}
