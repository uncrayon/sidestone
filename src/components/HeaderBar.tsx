import type { ReactNode } from "react";
import { WindowControls } from "./WindowControls";

/** The one bar across the top of the window. Its empty parts drag the window; a double-click maximizes it. */
export function HeaderBar({ title, subtitle, start, end }: { title: string; subtitle: string; start: ReactNode; end: ReactNode }) {
  return (
    <header className="go-headerbar" data-tauri-drag-region>
      <div className="go-headerbar-start" data-tauri-drag-region>{start}</div>
      <div className="go-headerbar-title" data-tauri-drag-region>
        <b data-tauri-drag-region>{title}</b>
        {subtitle && <span data-tauri-drag-region>{subtitle}</span>}
      </div>
      <div className="go-headerbar-end" data-tauri-drag-region>
        {end}
        <WindowControls />
      </div>
    </header>
  );
}
