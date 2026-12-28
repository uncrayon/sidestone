import { useEffect, useRef, useState } from "react";
import { isLive } from "../lib/board";
import { ask, get, set, stopAnswer, useStore } from "../lib/store";
import { suggestions } from "../lib/suggest";
import type { GameView } from "../lib/types";
import { Icon } from "./Icon";
import { ModelPicker } from "./ModelPicker";

export function Composer({ view }: { view: GameView }) {
  const [text, setText] = useState("");
  const area = useRef<HTMLTextAreaElement>(null);
  const settings = useStore((s) => s.settings);
  const providers = useStore((s) => s.providers);
  const ready = providers.some((p) => p.id === settings?.ai.provider && p.state === "ready");
  const answering = view.thread.some((e) => e.kind === "answer" && e.status === "streaming");
  const canSend = ready && !answering;

  useEffect(() => {
    const el = area.current!;
    el.style.height = "auto";
    el.style.height = `${Math.min(160, el.scrollHeight)}px`;
  }, [text]);

  const send = async (question: string) => {
    const q = question.trim();
    if (!q || !canSend) return;
    // Cleared only once the question is on its way, so a failure does not lose it.
    if (await ask(q)) setText("");
  };
  const type = (value: string) => {
    setText(value);
    if (settings?.pauseWhileTyping && get().playing) set({ playing: false });
  };
  const watching = !isLive(view) && settings?.pauseWhileTyping;
  return (
    <>
      {canSend && !text && (
        <div className="go-suggest">
          {suggestions(view, settings?.coach).map((s) => <button key={s} className="go-btn go-btn-small" onClick={() => send(s)}>{s}</button>)}
        </div>
      )}
      <form className="go-composer" onSubmit={(e) => { e.preventDefault(); void send(text); }}>
        <textarea
          ref={area} id="ask" rows={2} aria-label="Ask about this position" value={text} maxLength={4000}
          placeholder={!ready ? "Choose a model to ask questions" : watching ? "Ask while you watch. The game pauses while you type." : "Ask about this position"}
          onChange={(e) => type(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send(text);
            } else if (e.key === "Escape") e.currentTarget.blur();
          }}
        />
        <div className="go-composer-bar">
          <ModelPicker />
          <span className="go-spacer" />
          {answering ? (
            <button type="button" className="go-btn go-btn-circular" aria-label="Stop the answer" title="Stop the answer" onClick={stopAnswer}><Icon name="stop" className="filled" /></button>
          ) : (
            <button type="submit" className="go-btn go-btn-suggested go-btn-circular" aria-label="Send" title="Send" disabled={!canSend || !text.trim()}><Icon name="up" /></button>
          )}
        </div>
      </form>
    </>
  );
}
