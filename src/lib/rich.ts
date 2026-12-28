// Text from the coach and from models. Parsed into data and drawn by React, so nothing in it can become markup.
export type Inline =
  | { kind: "text"; text: string }
  | { kind: "bold"; text: string }
  | { kind: "point"; point: string }
  | { kind: "model" };

const POINT = /^[A-HJ-T](1\d|[1-9])$/i;

/** Splits into paragraphs, and each into text, **bold**, [[S14]] and [[model]]. Unknown marks stay as text. */
export function parseRich(text: string): Inline[][] {
  return text
    // While an answer streams, its last mark may be half there.
    .replace(/\[(\[[^\]\n]{0,12}\]?)?$/, "")
    .split(/\n\s*\n|\n(?=\s*(?:[-*•]|\d+[.)])\s)/)
    .map((p) => p.trim().replace(/^#{1,6}\s+/, "").replace(/^[-*]\s+/, "• "))
    .filter(Boolean)
    .map(parseLine);
}

function parseLine(line: string): Inline[] {
  const out: Inline[] = [];
  const add = (text: string) => {
    if (!text) return;
    const last = out[out.length - 1];
    if (last?.kind === "text") last.text += text;
    else out.push({ kind: "text", text });
  };
  let from = 0;
  for (const m of line.matchAll(/\[\[([^[\]]{1,24})\]\]|\*\*([^*]+)\*\*/g)) {
    add(line.slice(from, m.index));
    from = m.index + m[0].length;
    const mark = m[1]?.trim();
    if (m[2] !== undefined) out.push({ kind: "bold", text: m[2] });
    else if (POINT.test(mark)) out.push({ kind: "point", point: mark.toUpperCase() });
    else if (mark.toLowerCase() === "model") out.push({ kind: "model" });
    else add(mark);
  }
  add(line.slice(from));
  return out;
}
