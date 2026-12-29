import { expect, it, vi } from "vitest";
import type { EngineAsset, EngineStatus } from "../lib/types";

vi.mock("../lib/backend", () => ({ api: {}, errorText: String, on: () => () => {}, pickFile: async () => null }));
const { engineDone, recommended } = await import("./FirstRun");
const { AssetRow } = await import("../components/settings/EnginePage");
const { noVerdicts } = await import("../lib/engine");

const asset = (id: string, more: Partial<EngineAsset>): EngineAsset => ({
  id, kind: id.startsWith("engine") ? "engine" : "network", role: "engine", name: id, text: "Text.", bytes: 5_000_000, installed: false, available: true, reason: null, recommended: true, ...more,
});
const inside = { included: true, installed: true, available: false };
const mac = [asset("engine-included", inside), asset("network-quick", inside), asset("network-strong", {}), asset("network-human", {})];

it("on a Mac asks for the two networks that did not come with the app", () => {
  expect(recommended(mac).filter((a) => a.available && !a.installed).map((a) => a.id)).toEqual(["network-strong", "network-human"]);
  expect(engineDone(recommended(mac), () => false)).toBe(false);
  expect(engineDone(recommended(mac), (id) => id === "network-strong")).toBe(true);
  expect(engineDone([], () => false)).toBe(false);
});

it("shows what came with the app without a button to fetch or remove it", async () => {
  const { renderToString } = await import("react-dom/server");
  const { createElement } = await import("react");
  const row = (a: EngineAsset) => renderToString(createElement(AssetRow, { asset: a }));
  expect(row(mac[0])).toContain("Included");
  expect(row(mac[0])).not.toContain("<button");
  expect(row(mac[2])).toContain("Download network-strong");
});

it("says that no move is judged without the strong network", () => {
  const status = { state: "ready", checkedAvailable: false, message: null } as EngineStatus;
  expect(noVerdicts(status)).toContain("strong network");
  expect(noVerdicts({ ...status, checkedAvailable: true })).toBeNull();
  expect(noVerdicts({ ...status, state: "missing" })).toBeNull();
});
