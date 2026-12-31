// What a version brings, from docs/releases or from the network. Both are read the same way: only the
// headings and lists of the parts a person needs here, as plain text.
import { version } from "../../package.json";

export const VERSION: string = version;

export interface NewsPart { title: string; items: { lead: string; text: string }[] }

/** How to download it stands on the page of the release. In the app nobody needs that. */
const PARTS = /^(new|changed|repaired|good to know)$/i;
const MAX_ITEMS = 12;
const MAX_TEXT = 600;

export function readNews(markdown: string): NewsPart[] {
  const parts: NewsPart[] = [];
  let part: NewsPart | null = null;
  for (const line of markdown.split(/\r?\n/)) {
    const heading = /^##\s+(.+)$/.exec(line);
    if (heading) {
      const title = plain(heading[1]);
      part = PARTS.test(title) ? { title, items: [] } : null;
      if (part) parts.push(part);
      continue;
    }
    const item = /^[-*]\s+(?:\*\*([^*]+)\*\*)?(.*)$/.exec(line);
    if (item && part && part.items.length < MAX_ITEMS) part.items.push({ lead: plain(item[1] ?? ""), text: plain(item[2]) });
  }
  return parts.filter((p) => p.items.length > 0);
}
const plain = (text: string) => text.replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/\*\*|`/g, "").trim().slice(0, MAX_TEXT);

const texts = import.meta.glob<string>("../../docs/releases/*.md", { query: "?raw", import: "default" });
/** What this version brought. The app has the text itself. */
export async function ownNews(): Promise<NewsPart[]> {
  const text = texts[`../../docs/releases/v${VERSION}.md`];
  return text ? readNews(await text()) : [];
}

/** Whether this is the first start after an update. A first start of all is none. */
export function sawVersion(): boolean {
  const before = localStorage.getItem("sidestone.version");
  localStorage.setItem("sidestone.version", VERSION);
  // Version 0.2.0 and older left no number, but they left this when the person was past the welcome.
  return before ? before !== VERSION : localStorage.getItem("sidestone.welcomed") === "yes";
}
