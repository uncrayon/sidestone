import { useEffect, useRef, type ReactNode } from "react";

/** Something that opens from a button and closes on a click elsewhere or on Escape. `anchor` marks that button. */
export function Popover({ anchor, className, label, menu, onClose, children }: { anchor: string; className: string; label: string; menu?: boolean; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const button = () => document.querySelector<HTMLElement>(`[data-anchor="${anchor}"]`);
    const down = (e: PointerEvent) => {
      const t = e.target as Element;
      if (!ref.current?.contains(t) && !t.closest(`[data-anchor="${anchor}"]`)) close.current();
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close.current();
        button()?.focus();
      }
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (!menu || !step) return;
      const items = [...ref.current!.querySelectorAll<HTMLElement>("button:not([disabled])")];
      const at = items.indexOf(document.activeElement as HTMLElement);
      items[(at + step + items.length) % items.length]?.focus();
      e.preventDefault();
      e.stopPropagation();
    };
    window.addEventListener("pointerdown", down);
    window.addEventListener("keydown", key, true);
    ref.current?.querySelector<HTMLElement>("button, input")?.focus({ preventScroll: true });
    return () => {
      window.removeEventListener("pointerdown", down);
      window.removeEventListener("keydown", key, true);
    };
  }, [anchor, menu]);
  return (
    <div ref={ref} className={`go-popover popover ${className}`} role={menu ? "menu" : "group"} aria-label={label}>
      {children}
    </div>
  );
}
