/** Ranks a person can choose, "30k" up to "9d". */
export const LEVELS: string[] = [...Array.from({ length: 30 }, (_, i) => `${30 - i}k`), ...Array.from({ length: 9 }, (_, i) => `${i + 1}d`)];
/** The list with the saved value in it, even if it was written by hand. */
export const levelsWith = (level: string) => (!level || LEVELS.includes(level) ? LEVELS : [level, ...LEVELS]);

export const VISITS = [20, 40, 80, 150, 300, 600];
const VISIT_NAMES: Record<number, string> = { 20: "Fast", 40: "Normal", 80: "Careful", 150: "Thorough", 300: "Deep", 600: "Very deep" };
export const visitSteps = (now: number) => (VISITS.includes(now) ? VISITS : [...VISITS, now].sort((a, b) => a - b));
export const visitText = (n: number) => VISIT_NAMES[n] ?? "Own value";

/** A blunder always costs more than a mistake: moving one limit past the other takes the other along. `chosen` is what the person set, not where a limit was pushed. */
export function limits(patch: { mistakePoints?: number; blunderPoints?: number }, chosen: { mistakePoints: number; blunderPoints: number }) {
  const next = { ...chosen, ...patch };
  if (next.blunderPoints <= next.mistakePoints) {
    if (patch.blunderPoints !== undefined) next.mistakePoints = Math.max(1, next.blunderPoints - 1);
    else next.blunderPoints = next.mistakePoints + 1;
  }
  return { mistakePoints: next.mistakePoints, blunderPoints: next.blunderPoints };
}
