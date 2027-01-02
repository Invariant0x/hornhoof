import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import Connect, { FirstConnection } from "../ui/web/Connect";
import { connectionCopy } from "../ui/web/connectCopy";
import { draftFor, displayName } from "../ui/web/catalog";
import { availableConnections, standsOn } from "../ui/web/connectionFlow";
import { submit, type ConnectionProps } from "../ui/web/connectionFlow";

function example() {
  const data: Directory = {
    subscriptions: [],
    members: [
      { id: "captain", kind: "human", name: "Pilot", role: "Owner", machineId: "ship-31" },
      { id: "mira", kind: "agent", name: "Mira", role: "First officer" },
    ],
    machines: [{ id: "ship-31", name: "Deck", online: true, platform: "Linux" }],
  };
  return {
    data,
    locked: false,
    cancel: vi.fn(),
    skip: vi.fn(),
    onLive: vi.fn<NonNullable<ConnectionProps["onLive"]>>(),
  };
}

// V2 b04-connect and b04-cards cover single selection, named profiles
// and one mark per item. Here the host is the test boundary.
const providers = [
  ["Claude", "claude"],
  ["Codex", "codex"],
  ["Kimi", "kimi"],
  ["GLM", "glm"],
  ["Antigravity", "antigravity"],
  ["Grok", "grok"],
  ["API", "custom_api"],
  ["Local model", "local_model"],
] as const;

test("both surfaces offer the same eight unselected V2 radio choices, in every locale", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const props = example();
    for (const [first, form] of [
      [true, <FirstConnection {...props} />],
      [false, <Connect {...props} />],
    ] as const) {
      const html = renderToStaticMarkup(<LocaleProvider initial={language}>{form}</LocaleProvider>);
      const options = Array.from(html.matchAll(/<input [^>]*type="radio"[^>]*>/g), (m) => m[0]);
      expect(options).toHaveLength(8);
      for (const [index, [name, id]] of providers.entries()) {
        const choice = options[index]!;
        expect(choice).toContain('aria-label="' + (id === "local_model" ? connectionCopy[language].localModel : name) + '"');
        expect(choice).toContain('value="' + id + '"');
        expect(choice).toContain('name="plan-provider"');
        expect(choice).not.toContain("checked");
      }
      expect(html.match(/data-mark="/g)).toHaveLength(8);
      expect(html.match(/<form /g)).toHaveLength(1);
      expect(html.includes(connectionCopy[language].skip)).toBe(first);
      expect(html.includes(connectionCopy[language].note)).toBe(first);
      expect(html).toContain("OpenCode");
      expect(html).not.toMatch(
        /<dialog|<select|Демо|Demo|ChatGPT|OpenAI API|Pilot|Deck|OpenRouter|type="password"/,
      );
      expect(props.onLive).not.toHaveBeenCalled();
    }
  }
});

test("only the host can confirm a profile and then assign it to Mira", () => {
  const props = example();
  for (const [provider, key] of providers) {
    const draft = {
      ...draftFor(props.data, provider),
      ownerId: "other",
      machineId: "other",
      name: "  Primary  ",
    };
    expect(submit(props, draft)).toBeUndefined();
    const [requested, unmodified, pending] = props.onLive.mock.calls.at(-1)!;
    expect(requested).toBe(key);
    expect(pending).toMatchObject({
      provider,
      ownerId: "captain",
      machineId: "ship-31",
      name: "Primary",
    });
    expect(unmodified).toBe(props.data);
    expect(unmodified.subscriptions).toHaveLength(0);
    expect(unmodified.members[1]?.subscriptionId).toBeUndefined();
  }
});

test("unavailable installation or an unsupported provider never falls back to demo", () => {
  const props = example();
  expect(submit(props, draftFor(props.data, "unsupported"))).toBe("noProvider");
  expect(submit({ ...props, targetMemberId: "captain" }, draftFor(props.data, "Claude"))).toBe(
    "missingAgent",
  );
  props.data.machines = [];
  expect(submit(props, draftFor(props.data, "Claude"))).toBe("noInstallation");
  expect(props.onLive).not.toHaveBeenCalled();
});

test("welcome stays local, a remote account follows its verified machine, and read-only never opens demo", () => {
  const props = example();
  props.data.members.push({ id: "owner-b", name: "Second", kind: "human", role: "Member" });
  props.data.machines.push({
    id: "other",
    name: "Other",
    ownerId: "owner-b",
    online: true,
    platform: "Linux",
  });
  const draft = draftFor(props.data, "Claude");
  expect(submit(props, draft)).toBeUndefined();
  expect(props.onLive.mock.calls[0]?.[2]).toMatchObject({ ownerId: "captain", machineId: "ship-31" });
  expect(submit({ ...props, targetMemberId: "mira" }, draft, "other")).toBeUndefined();
  const [, unchanged, account, target] = props.onLive.mock.calls[1]!;
  expect(target).toBe("mira");
  expect(account).toMatchObject({ ownerId: "owner-b", machineId: "other" });
  expect(unchanged.subscriptions).toHaveLength(0);
  props.data.machines[1]!.online = false;
  expect(submit(props, draft, "other")).toBe("noInstallation");
  const restricted = { ...props, canLink: false, onLive: undefined };
  expect(submit(restricted, draft)).toBe("linkUnavailable");
  expect(renderToStaticMarkup(<FirstConnection {...restricted} />)).toContain(
    connectionCopy.en.linkUnavailable,
  );
  expect(renderToStaticMarkup(<Connect {...props} onLive={undefined} />)).toContain(
    connectionCopy.en.noProvider,
  );
});

test("legacy accounts remain usable, named and linked without duplicate provider choices", () => {
  const { data } = example();
  data.subscriptions = ["ChatGPT", "OpenAI API"].map((provider, i) => ({
    name: provider,
    provider,
    id: "s" + i,
    profileId: "p" + i,
    enabled: true,
    ownerId: "captain",
    machineId: "ship-31",
  }));
  expect(availableConnections(data).map(displayName)).toEqual(["Codex", "API"]);
  expect(data.subscriptions.map((s) => s.provider)).toEqual(["ChatGPT", "OpenAI API"]);
  expect(displayName({ name: "Desk", provider: "ChatGPT" })).toBe("Desk");
  expect(draftFor(data, "Codex").name).toBe("Codex 2");
  expect(submit({ ...example(), data }, { provider: "Codex", name: "codex" })).toBe("duplicateName");
});

test("a subscription stands only on the computers of its own person", () => {
  const props = example();
  const { data } = props;
  data.members.push({ id: "vasya", name: "Vasya", kind: "human", role: "Member" });
  data.machines.push({ id: "tower", name: "Tower", ownerId: "vasya", online: true, platform: "Linux" });
  // A computer that names nobody is the captain's.
  expect(standsOn(data, "captain", "ship-31")).toBe(true);
  expect(standsOn(data, "vasya", "tower")).toBe(true);
  expect(standsOn(data, "captain", "tower")).toBe(false);
  expect(standsOn(data, "vasya", "ship-31")).toBe(false);
  // The captain signs in here: another person's computer is not offered, so there is nothing to choose.
  const picker = () => renderToStaticMarkup(<Connect {...props} />);
  expect(picker()).toContain('data-machines="false"');
  data.machines.push({ id: "spare", name: "Spare", ownerId: "captain", online: true, platform: "Linux" });
  expect(picker()).toContain('data-machines="true"');
  expect(picker()).not.toContain("Tower");
});

test("a person with no computer of their own is told to add one, not to check the connection", () => {
  const props = example();
  props.data.members.push({ id: "liza", kind: "human", name: "Liza", role: "Engineer" });
  const html = renderToStaticMarkup(<LocaleProvider initial="en"><Connect {...props} viewer="liza" /></LocaleProvider>);
  expect(html).toContain(connectionCopy.en.noComputer);
  expect(html).not.toContain(connectionCopy.en.noInstallation);
  // With a way to the computers, a button takes them there.
  const led = renderToStaticMarkup(<LocaleProvider initial="en"><Connect {...props} viewer="liza" onComputers={() => {}} /></LocaleProvider>);
  expect(led).toContain("Add computer");
  expect(html).not.toContain("Add computer");
});

test("a mark drawn in the text colour goes through the mask, so the dark theme shows it", async () => {
  const { ProviderMark } = await import("../ui/web/ProviderMark");
  for (const provider of ["Claude", "Codex"]) {
    const html = renderToStaticMarkup(<ProviderMark provider={provider} />);
    expect(html, provider).toContain("--mark:");
    expect(html, provider).not.toContain("<img");
  }
});

test("the Grok mark is painted white in its file, as a shirt takes it without our colours", async () => {
  const { default: svg } = await import("../ui/web/assets/marks/grok.svg?raw");
  expect(svg).toContain('fill="#FFFFFF"');
  expect(svg).not.toContain("currentColor");
});
