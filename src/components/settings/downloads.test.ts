import { expect, it, vi } from "vitest";

let there = () => {};
const cancel = vi.fn(async () => {});
vi.mock("../../lib/backend", () => ({ api: { updateDownload: () => new Promise<void>((r) => (there = r)), downloadCancel: cancel }, errorText: String, on: () => () => {} }));
const { downloadUpdate, stopDownload } = await import("./downloads");

it("does not go on after Stop, even when everything was there already", async () => {
  const first = downloadUpdate(10);
  await stopDownload("update");
  there();
  expect(await first).toBe(false);
  expect(cancel).toHaveBeenCalledWith("update");
  const second = downloadUpdate(10);
  there();
  expect(await second).toBe(true);
});
