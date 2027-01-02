import type { ReactElement, ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { ConfirmInline, ConfirmWindow } from "./Confirm";
import { Window } from "./Window";

const drawn = (node: ReactNode) => renderToStaticMarkup(<LocaleProvider initial="en">{node}</LocaleProvider>);
const nothing = () => {};

it("asks with «Cancel» before the dangerous button; busy holds both, a missing choice only the second", () => {
  const buttons = (busy: boolean, blocked: boolean) =>
    drawn(
      <ConfirmWindow title="Remove Mira" confirm="Remove" busy={busy} blocked={blocked} onCancel={nothing} onConfirm={nothing}>
        <p>Mira loses access.</p>
      </ConfirmWindow>,
    ).match(/<button(?:(?!<\/button>).)*<\/button>/g)!.slice(-2);
  const held = (busy: boolean, blocked: boolean) => buttons(busy, blocked).map((b) => / disabled=""/.test(b));
  expect(buttons(false, false).map((b) => b.replace(/<[^>]*>/g, ""))).toEqual(["Cancel", "Remove"]);
  expect(held(false, false)).toEqual([false, false]);
  expect(held(false, true)).toEqual([false, true]);
  expect(held(true, false)).toEqual([true, true]);
});

it("stacked modal windows get distinct aria-labelledby IDs matching their own headings", () => {
  const html = drawn(
    <Window size="note" title="Settings" onClose={nothing}>
      <ConfirmWindow title="Turn game mode off?" confirm="Turn off" busy={false} onCancel={nothing} onConfirm={nothing}>
        <p>Stop</p>
      </ConfirmWindow>
    </Window>,
  );
  const labelledBy = [...html.matchAll(/<dialog\b[^>]*\baria-labelledby="([^"]+)"/g)].map((m) => m[1]);
  const headings = [...html.matchAll(/<h1\b[^>]*\bid="([^"]+)"[^>]*>([^<]+)<\/h1>/g)].map((m) => [m[1], m[2]]);
  expect(labelledBy).toHaveLength(2);
  expect(new Set(labelledBy).size).toBe(2);
  expect(headings).toEqual([
    [labelledBy[0], "Settings"],
    [labelledBy[1], "Turn game mode off?"],
  ]);
});

// In place there is no DOM to press: the state is held here and the drawing taken again.
const state = vi.hoisted(() => ({ on: false, asked: false }));
vi.mock("react", async (original) => {
  const react = await original<typeof import("react")>();
  return {
    ...react,
    useState: (first: unknown) =>
      state.on && first === false ? [state.asked, (next: boolean) => (state.asked = next)] : react.useState(first),
  };
});

it("in place the row gives way to the question and its answers until it is cancelled", () => {
  state.on = true;
  let ask = nothing;
  const row = () =>
    ConfirmInline({
      question: "Delete the key?",
      confirm: "Delete",
      busy: false,
      onConfirm: nothing,
      children: (open) => {
        ask = open;
        return <button>Edit</button>;
      },
    });
  expect(drawn(row())).toBe("<button>Edit</button>");
  ask();
  const asked = row() as ReactElement<{ children: [unknown, ReactElement<{ onCancel: () => void }>] }>;
  expect(drawn(asked)).toContain("Delete the key?");
  expect(drawn(asked)).not.toContain("Edit");
  asked.props.children[1].props.onCancel();
  expect(drawn(row())).toBe("<button>Edit</button>");
});
