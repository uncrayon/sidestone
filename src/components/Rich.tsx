import { useMemo } from "react";
import { parseRich, type Inline } from "../lib/rich";
import { get, set, useStore } from "../lib/store";
import { SourceChip } from "./SourceChip";

/** A point named in text. Pointing at it shows it on the board; a click keeps it there. */
export function Spot({ point, moveNumber }: { point: string; moveNumber: number }) {
  const pinned = useStore((s) => s.preview?.pinned === true && s.preview.point === point && s.preview.moveNumber === moveNumber);
  const show = () => !get().preview?.pinned && set({ preview: { point, moveNumber, pinned: false } });
  const hide = () => !get().preview?.pinned && set({ preview: null });
  return (
    <button
      type="button" className="go-spot" title={pinned ? "Hide it on the board" : `Show ${point} on the board`} aria-pressed={pinned}
      onPointerEnter={show} onPointerLeave={hide} onFocus={show} onBlur={hide}
      onClick={() => set({ preview: pinned ? null : { point, moveNumber, pinned: true } })}
    >
      {point}
    </button>
  );
}

const closing = (x?: Inline) => (x?.kind === "text" ? /^[.,;:!?)]*/.exec(x.text)![0] : "");

/** Text from the coach or a model: paragraphs, bold, points and the "not checked" chip. Nothing else is read as markup. */
export function Rich({ text, moveNumber }: { text: string; moveNumber: number }) {
  const paragraphs = useMemo(() => parseRich(text), [text]);
  return paragraphs.map((p, i) => (
    <p key={i}>
      {p.map((x, j) => {
        if (x.kind === "point") {
          const spot = <Spot key={j} point={x.point} moveNumber={moveNumber} />;
          // The full stop after a point must not start the next line.
          return closing(p[j + 1]) ? <span key={j} className="nowrap">{spot}{closing(p[j + 1])}</span> : spot;
        }
        if (x.kind === "model") return <SourceChip key={j} kind="model" label="General Go advice" />;
        return x.kind === "bold" ? <b key={j}>{x.text}</b> : p[j - 1]?.kind === "point" ? x.text.slice(closing(x).length) : x.text;
      })}
    </p>
  ));
}
