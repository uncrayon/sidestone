import { useState } from "react";
import { go, refreshProviders, saveSettings, useStore } from "../lib/store";
import type { AiProvider } from "../lib/types";
import { Icon } from "./Icon";
import { Popover } from "./Popover";

export const how = (p: AiProvider) => (p.kind === "plan" ? "your plan" : "API key");

/** Which model answers. Models that are not set up lead to Settings. */
export function ModelPicker() {
  const [open, setOpen] = useState(false);
  const settings = useStore((s) => s.settings);
  const providers = useStore((s) => s.providers);
  const ready = providers.filter((p) => p.state === "ready");
  const current = ready.find((p) => p.id === settings?.ai.provider);
  const model = current?.models.find((m) => m.id === settings?.ai.model);
  if (!settings) return null;
  const pick = (provider: string, id: string | null) => {
    void saveSettings({ ai: { ...settings.ai, provider, model: id } });
    setOpen(false);
  };
  return (
    <span className="picker">
      <button
        className="go-btn go-btn-flat go-btn-small" data-anchor="models" aria-haspopup="menu" aria-expanded={open}
        onClick={() => { if (!open) void refreshProviders(); setOpen(!open); }}
      >
        <span className="go-ellipsis">{current ? `${current.name} · ${model?.name ?? how(current)}` : "Choose a model"}</span>
        <Icon name="down" />
      </button>
      {open && (
        <Popover anchor="models" className="menu picker-menu" label="Answer with" menu onClose={() => setOpen(false)}>
          {ready.map((p) => (
            <div key={p.id} role="group" aria-label={p.name}>
              <div className="picker-head">{p.name} · {how(p)}</div>
              {[...(p.kind === "key" && p.id !== "local" ? [] : [{ id: null, name: "Default model" }]), ...p.models].map((m) => {
                const on = p.id === current?.id && m.id === (model?.id ?? null);
                return (
                  <button key={m.id ?? ""} className="menu-item" role="menuitemradio" aria-checked={on} onClick={() => pick(p.id, m.id)}>
                    {m.name}{on && <Icon name="check" />}
                  </button>
                );
              })}
            </div>
          ))}
          {ready.length === 0 && <p className="go-caption go-dim picker-note">No model is set up yet. The board, the engine and the notes work without one.</p>}
          <div className="menu-sep" />
          <button className="menu-item" role="menuitem" onClick={() => go({ name: "settings", section: "models" })}>Set up models<Icon name="settings" /></button>
        </Popover>
      )}
    </span>
  );
}
