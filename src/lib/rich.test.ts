import { expect, it } from "vitest";
import { parseRich } from "./rich";

it("turns marks into chips and leaves everything else as text", () => {
  expect(parseRich("Play [[r16]], **not** S14. [[model]]")).toEqual([
    [{ kind: "text", text: "Play " }, { kind: "point", point: "R16" }, { kind: "text", text: ", " }, { kind: "bold", text: "not" }, { kind: "text", text: " S14. " }, { kind: "model" }],
  ]);
  const html = '<img src=x onerror="alert(1)"> [a](https://example.com) [[I5]] [[Z99]]';
  expect(parseRich(html)).toEqual([[{ kind: "text", text: '<img src=x onerror="alert(1)"> [a](https://example.com) I5 Z99' }]]);
});

it("hides a mark that is still being written", () => {
  for (const cut of ["At [", "At [[", "At [[R1", "At [[R16", "At [[R16]"]) expect(parseRich(cut)).toEqual([[{ kind: "text", text: "At" }]]);
});

it("splits paragraphs and lists, and drops heading marks", () => {
  expect(parseRich("## Plan\n\n- one\n- two\n\nstill\nhere").map((p) => (p[0] as { text: string }).text)).toEqual(["Plan", "• one", "• two", "still\nhere"]);
});
