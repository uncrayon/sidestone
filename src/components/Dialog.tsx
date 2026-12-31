import { useEffect, useRef, type ReactNode } from "react";

/** A modal window. The browser keeps the focus inside, closes it on Escape and gives the focus back. */
export function Dialog({ title, width, onClose, children }: { title: string; width: number; onClose: () => void; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current!;
    if (!d.open) d.showModal();
    d.querySelector<HTMLElement>("[data-first]")?.focus();
    return () => d.close();
  }, []);
  return (
    <dialog
      ref={ref}
      className="go-dialog dialog"
      style={{ width: `min(${width}px, calc(100vw - 32px))` }}
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      // Some browsers close it at the second Escape whatever the page says.
      onClose={() => {
        const d = ref.current;
        if (!d?.isConnected || d.open) return;
        d.showModal();
        onClose();
      }}
      onPointerDown={(e) => e.target === ref.current && isOutside(e, ref.current) && onClose()}
    >
      {children}
    </dialog>
  );
}
function isOutside(e: { clientX: number; clientY: number }, el: HTMLElement) {
  const r = el.getBoundingClientRect();
  return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
}
