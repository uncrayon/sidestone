import { dateText as plainDate } from "../../lib/board";

/** "232 kB", "4.9 MB", "212 MB". */
export function bytesText(bytes: number): string {
  if (bytes < 1_000_000) return `${Math.max(1, Math.round(bytes / 1000))} kB`;
  const mb = bytes / 1_000_000;
  return mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${mb < 10 ? Number(mb.toFixed(1)) : Math.round(mb)} MB`;
}
export const plural = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

/** "Today", "Yesterday", "22 December" this year, or the whole date. */
export function dateText(date: string, now = new Date()): string {
  const m = /^(\d{4})-(\d\d)-(\d\d)$/.exec(date.trim());
  const days = m && Math.round((Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()) - Date.UTC(Number(m[1]), Number(m[2]) - 1, Number(m[3]))) / 86_400_000);
  return days === 0 ? "Today" : days === 1 ? "Yesterday" : plainDate(date).replace(new RegExp(` ${now.getFullYear()}$`), "");
}
export const sizeText = (n: number) => `${n}×${n}`;

/** When a server last said which version is the newest. */
export function lookedText(seconds: number | null, now = new Date()): string {
  if (seconds === null) return "Not looked yet";
  const at = new Date(seconds * 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  const day = dateText(`${at.getFullYear()}-${two(at.getMonth() + 1)}-${two(at.getDate())}`, now);
  return `Last looked: ${day === "Today" || day === "Yesterday" ? day.toLowerCase() : day}, ${two(at.getHours())}:${two(at.getMinutes())}`;
}
