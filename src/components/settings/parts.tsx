import { useEffect, useId, useRef, useState, type CSSProperties, type ReactNode } from "react";
import type { DownloadProgress } from "../../lib/types";
import { Dialog } from "../Dialog";
import { Icon, type IconName } from "../Icon";
import { stopDownload } from "./downloads";
import { bytesText } from "./format";

export function Group({ label, end, children }: { label: string; end?: ReactNode; children: ReactNode }) {
  return (
    <section aria-label={label}>
      <div className="view-group-head">
        <h2 className="go-group-label">{label}</h2>
        {end}
      </div>
      <div className="go-list">{children}</div>
    </section>
  );
}

/** One line of a settings list. `htmlFor` makes the text a label of the control. */
export function Row({ title, text, icon, htmlFor, children }: { title: ReactNode; text?: ReactNode; icon?: IconName; htmlFor?: string; children?: ReactNode }) {
  return (
    <div className="go-row">
      {icon && <Icon name={icon} />}
      <span className="go-row-text">
        {htmlFor ? <label htmlFor={htmlFor}><b>{title}</b></label> : <b>{title}</b>}
        {text && <small>{text}</small>}
      </span>
      {children}
    </div>
  );
}

export function SwitchRow({ title, text, checked, onChange }: { title: string; text?: string; checked: boolean; onChange: (on: boolean) => void }) {
  const id = useId();
  return (
    <Row title={title} text={text} htmlFor={id}>
      <input id={id} className="go-switch" type="checkbox" role="switch" checked={checked} onChange={(e) => onChange(e.target.checked)} />
    </Row>
  );
}

export function Segments<T extends string | number | null>({ label, value, options, onChange }: { label: string; value: T; options: { value: T; name: string }[]; onChange: (v: T) => void }) {
  return (
    <span className="go-seg" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={String(o.value)} type="button" aria-pressed={o.value === value} onClick={() => o.value !== value && onChange(o.value)}>{o.name}</button>
      ))}
    </span>
  );
}

/** A slider that follows the hand at once and saves when it comes to rest. */
export function SliderRow({ title, text, value, min, max, step = 1, show, onChange }: { title: string; text?: string; value: number; min: number; max: number; step?: number; show: (v: number) => string; onChange: (v: number) => void }) {
  const id = useId();
  const [at, setAt] = useState(value);
  const waiting = useRef<{ timer: number; value: number } | null>(null);
  const save = useRef(onChange);
  save.current = onChange;
  useEffect(() => {
    if (!waiting.current) setAt(value);
  }, [value]);
  const flush = () => {
    if (!waiting.current) return;
    clearTimeout(waiting.current.timer);
    const v = waiting.current.value;
    waiting.current = null;
    save.current(v);
  };
  // Leaving the page right after a change must not lose it.
  useEffect(() => flush, []);
  const move = (v: number) => {
    setAt(v);
    clearTimeout(waiting.current?.timer);
    waiting.current = { value: v, timer: window.setTimeout(flush, 250) };
  };
  return (
    <Row title={title} text={text} htmlFor={id}>
      <input
        id={id} className="go-slider" type="range" min={min} max={max} step={step} value={at} aria-valuetext={show(at)}
        style={{ "--fill": max > min ? (at - min) / (max - min) : 0 } as CSSProperties}
        onChange={(e) => move(Number(e.target.value))} onPointerUp={flush} onBlur={flush}
      />
      <span className="go-num view-value">{show(at)}</span>
    </Row>
  );
}

/** Name, text and the state of something that can be downloaded: progress, an error, or `children`. */
export function DownloadRow({ title, text, progress, onRetry, children }: { title: string; text: ReactNode; progress: DownloadProgress | undefined; onRetry: () => void; children: ReactNode }) {
  const running = progress?.state === "running";
  const share = running && progress.total ? Math.min(1, progress.done / progress.total) : null;
  return (
    <div className="go-row">
      <span className="go-row-text">
        <b>{title}</b>
        <small>{text}</small>
        {running && (
          <span className="go-progress view-progress" role="progressbar" aria-label={`Downloading ${title}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={share === null ? undefined : Math.round(share * 100)}>
            <span style={{ width: `${(share ?? 0) * 100}%` }} />
          </span>
        )}
        {progress?.state === "failed" && <small className="view-error" role="alert">{progress.error ?? "The download failed."}</small>}
      </span>
      {running ? (
        <>
          <span className="go-num go-dim">{share === null ? bytesText(progress.done) : `${Math.floor(share * 100)}%`}</span>
          <button type="button" className="go-btn go-btn-small" aria-label={`Stop downloading ${title}`} onClick={() => void stopDownload(progress.id)}>Stop</button>
        </>
      ) : progress?.state === "failed" ? (
        <button type="button" className="go-btn go-btn-small" onClick={onRetry}><Icon name="retry" />Try again</button>
      ) : (
        children
      )}
    </div>
  );
}

export function Status({ kind, children }: { kind: "ok" | "warn" | "busy"; children: ReactNode }) {
  return (
    <span className={`go-status ${kind === "ok" ? "go-status-ok" : kind === "warn" ? "go-status-warn" : ""}`}>
      <Icon name={kind === "ok" ? "check" : kind === "warn" ? "warn" : "spinner"} />
      {children}
    </span>
  );
}

/** Asks before something is deleted. Stays open and says why when it does not work. */
export function Confirm({ title, text, action, onDo, onClose }: { title: string; text: string; action: string; onDo: () => Promise<void>; onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async () => {
    setBusy(true);
    try {
      await onDo();
      onClose();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <Dialog title={title} width={420} onClose={onClose}>
      <h2 className="go-title-2">{title}</h2>
      <p className="view-dialog-text">{text}</p>
      {error && <p className="view-error" role="alert">{error}</p>}
      <div className="view-dialog-actions">
        <button type="button" className="go-btn" autoFocus onClick={onClose}>Cancel</button>
        <button type="button" className="go-btn go-btn-destructive" disabled={busy} onClick={() => void run()}>{action}</button>
      </div>
    </Dialog>
  );
}

/** Escape leaves the page, unless something on top of it or a text field takes the key. */
export function useEscape(onLeave: () => void) {
  const leave = useRef(onLeave);
  leave.current = onLeave;
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || document.querySelector("dialog[open], .popover")) return;
      if (!(e.target as Element).closest?.("input:not([type=checkbox], [type=range]), select, textarea")) leave.current();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);
}
