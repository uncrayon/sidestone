import { beforeEach, expect, test, vi } from "vitest";
import { limits } from "./levels";

const calls = vi.hoisted(() => ({ install: vi.fn(), cancel: vi.fn(async () => {}) }));
vi.mock("../../lib/backend", () => ({
  api: { engineInstall: calls.install, packDownload: calls.install, downloadCancel: calls.cancel },
  errorText: (e: unknown) => String(e), on: () => () => {},
}));
beforeEach(() => void vi.resetModules());

test("a blunder always costs more than a mistake", () => {
  const now = { mistakePoints: 6, blunderPoints: 12 };
  expect(limits({ mistakePoints: 14 }, now)).toEqual({ mistakePoints: 14, blunderPoints: 15 });
  expect(limits({ blunderPoints: 4 }, now)).toEqual({ mistakePoints: 3, blunderPoints: 4 });
  expect(limits({ mistakePoints: 8 }, now)).toEqual({ mistakePoints: 8, blunderPoints: 12 });
});

/** Reads the store the way a component does. */
async function store() {
  const { renderToString } = await import("react-dom/server");
  const { createElement } = await import("react");
  const d = await import("./downloads");
  const state = () => {
    let now: ReturnType<typeof d.useDownloads> = {};
    renderToString(createElement(() => ((now = d.useDownloads()), null)));
    return now;
  };
  return { ...d, state };
}

test("a download that the person stopped is not shown as failed, one that broke is", async () => {
  const d = await store();
  let fail = (_: string) => {};
  calls.install.mockImplementation(() => new Promise((_, no) => (fail = no)));
  const first = d.installAsset("net", 100);
  await d.stopDownload("net");
  d.receive({ id: "net", done: 50, total: 100, state: "running", error: null }); // was already on its way
  fail("Cancelled");
  await first;
  expect(d.state()).toEqual({});

  const second = d.installAsset("net", 100);
  d.receive({ id: "net", done: 50, total: 100, state: "running", error: null });
  expect(d.state().net.done).toBe(50);
  fail("The disk is full.");
  await second;
  expect(d.state().net).toMatchObject({ state: "failed", error: "The disk is full." });
});
