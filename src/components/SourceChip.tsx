import type { Source, SourceKind } from "../lib/types";
import { Icon, type IconName } from "./Icon";

const LOOK: Record<SourceKind, { icon: IconName; says: string }> = {
  engine: { icon: "cpu", says: "From the engine" },
  board: { icon: "grid", says: "Read from the board" },
  record: { icon: "scroll", says: "From the game record" },
  model: { icon: "bulb", says: "From the model's own knowledge. Not checked by the engine" },
};

/** Says where a claim comes from. */
export function SourceChip({ kind, label }: Source) {
  const look = LOOK[kind];
  return (
    <span className={`go-source go-source-${kind}`} title={look.says}>
      <Icon name={look.icon} />
      {label}
    </span>
  );
}
