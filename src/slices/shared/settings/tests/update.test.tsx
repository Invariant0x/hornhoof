import { Switch } from "#controls";
import { expect, test } from "vitest";
import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { CheckResult, UpdateLines, UpdateOffer, type Update } from "../ui/web/update";

const base: Update = {
  current: "0.3.3",
  available: null,
  fullInstall: false,
  auto: false,
  installing: false,
  waiting: false,
  error: null,
};

type Row = ReactElement<{ onClick: () => void }>;
function find(node: ReactNode): Row | undefined {
  if (Array.isArray(node)) return node.map(find).find(Boolean);
  if (!isValidElement<{ children?: ReactNode; onClick: () => void }>(node)) return undefined;
  return node.type === Switch ? node : find(node.props.children);
}

test("automatic updates are a switch that says what was chosen", () => {
  const chosen: unknown[] = [];
  let row: Row | undefined;
  const Probe = () => {
    const lines = UpdateLines({ update: { ...base, auto: true }, choose: (choice) => chosen.push(choice) });
    row = find(lines);
    return lines;
  };
  expect(renderToStaticMarkup(<Probe />)).toContain('role="switch" aria-checked="true"');
  row!.props.onClick();
  expect(chosen).toEqual([{ auto: false }]);
});

test("the version line is always there, with the offer when there is one", () => {
  const line = (available: string | null) =>
    renderToStaticMarkup(<UpdateLines update={{ ...base, available }} choose={() => {}} />);
  expect(line(null)).toContain("<p>Version 0.3.3</p>");
  expect(line("2.0.0")).toContain("Version 0.3.3 · available 2.0.0");
});

test("while a version is downloading or waits there is nothing to press", () => {
  for (const busy of [{ installing: true }, { waiting: true }]) {
    const html = renderToStaticMarkup(
      <UpdateOffer update={{ ...base, available: "2.0.0", ...busy }} install={() => {}} later={<button>Later</button>} />,
    );
    expect(html).toContain('role="status"');
    expect(html).not.toContain("<button");
  }
});

test("the download says how far it is, then that it is unpacked", () => {
  const line = (percent: number) =>
    renderToStaticMarkup(<UpdateOffer update={{ ...base, available: "2.0.0", installing: true, percent }} install={() => {}} />);
  expect(line(0)).toContain("Downloading…</p>");
  expect(line(42)).toContain("Downloading… 42%");
  expect(line(100)).toContain("Unpacking…");
});

test("a press says the version is the latest, offers the newer one, or that it could not check", () => {
  const shown = (outcome: "asking" | "asked" | "failed", available: string | null = null) =>
    renderToStaticMarkup(
      <CheckResult update={{ ...base, available }} outcome={outcome} check={() => {}} install={() => {}} />,
    );
  expect(shown("asking", "2.0.0")).toBe("");
  expect(shown("asked")).toContain("You have the latest version");
  expect(shown("asked", "2.0.0")).toContain("2.0.0");
  expect(shown("asked", "2.0.0")).toContain("Update now");
  expect(shown("failed")).toContain("Could not check");
  expect(shown("failed")).not.toContain("latest");
});
