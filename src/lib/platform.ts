import { inTauri } from "./backend";

export type Platform = "linux" | "macos" | "windows" | "web";

const ua = navigator.userAgent;
export const isMac = /Mac OS X|Macintosh/.test(ua);
/** Which window buttons to draw. A plain browser has none. */
export const platform: Platform = !inTauri ? "web" : isMac ? "macos" : /Windows/.test(ua) ? "windows" : "linux";
/** The key for shortcuts, written the way this system writes it. */
export const ctrl = isMac ? "⌘" : "Ctrl+";
