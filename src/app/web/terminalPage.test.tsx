import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { LocaleProvider } from "#locale";
import previewSrc from "./preview.tsx?raw";
import pageSrc from "./TerminalPage.tsx?raw";
import { TerminalPage, keepEscape, quietOutside, setupTerminal, signInFor } from "./TerminalPage";

// Owner (U4/F66): "Open terminal" from the chat, the crew card and the Bridge leads to a terminal page under
// the host's common header (placement="page"), not a dialog over the whole app.
const pageAt = previewSrc.indexOf("<TerminalPage");
const panelAt = previewSrc.indexOf("{shownPanel && shownPanel !== \"chat\" && !showGuide && (");

describe("U4: the terminal is a page of the host", () => {
  it("renders the console as a page region in the host's content area", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <TerminalPage title="Терминал">
          <p>console</p>
        </TerminalPage>
      </LocaleProvider>,
    );
    expect(html).toContain('aria-label="Терминал"');
    expect(html).not.toContain("<dialog");
    expect(previewSrc.slice(pageAt, previewSrc.indexOf("</TerminalPage>", pageAt))).toMatch(/<Terminal\s[^>]*placement="page"/);
  });

  it("leaves Escape to the console: the screens under the page never see it", () => {
    const stop = vi.fn();
    keepEscape({ key: "Escape", stopPropagation: stop });
    keepEscape({ key: "Enter", stopPropagation: stop });
    expect(stop).toHaveBeenCalledTimes(1);
  });

  it("Escape with the focus outside the page (on body) closes nothing under it", () => {
    const inside = {};
    const page = { contains: (node: unknown) => node === inside };
    const outside = { key: "Escape", target: {}, preventDefault: vi.fn() };
    quietOutside(outside, page);
    expect(outside.preventDefault).toHaveBeenCalledTimes(1);
    const own = { key: "Escape", target: inside, preventDefault: vi.fn() };
    quietOutside(own, page);
    expect(own.preventDefault).not.toHaveBeenCalled();
    expect(pageSrc).toMatch(/addEventListener\("keydown", quiet, true\)/);
    const other = { key: "a", target: {}, preventDefault: vi.fn() };
    quietOutside(other, page);
    expect(other.preventDefault).not.toHaveBeenCalled();
  });

  it("lies over the screen it came from, which stays mounted and out of reach", () => {
    expect(panelAt).toBeGreaterThan(0);
    expect(pageAt).toBeGreaterThan(panelAt);
    expect(previewSrc.slice(panelAt)).toMatch(/^\{shownPanel && shownPanel !== "chat" && !showGuide && \(\s*<div inert=\{panel === "terminal"\} hidden=\{panel === "chat"\}>\s*<Window\s/);
  });

  it("keeps the chat of the communication centre mounted under it, however the chat was opened", () => {
    // F76: an opened chat holds its typed text; one reached by its address is opened too.
    expect(previewSrc).toContain('if (panel === "chat" && !workOpened) mountChat(true);');
  });

  it("gives a card opened by its address the same buttons as one opened from the Bridge", () => {
    // F76: «Personality» needs the life of the crew, so it is read for the card as well as for the Bridge.
    expect(previewSrc).toContain('useLife(!!server && world === true && (!panel || panel === "crew"));');
  });

  it("is the owner's only way to the console: chat, Bridge, card and setup all open the page", () => {
    expect(previewSrc.match(/<Terminal\s/g)).toHaveLength(1);
    const ways = previewSrc.match(/onTerminal=\{owner \? \(id\) => openAgentTerminal\(id, "(chat|messenger|profile)"\) : undefined\}/g) ?? [];
    expect(ways).toHaveLength(3);
    expect(previewSrc).toMatch(/useSetupTerminal\(\{[\s\S]*?open: openAgentTerminal,/);
    expect(pageSrc).toMatch(/s\.open\(id, "setup"\)/);
  });

  it("opens the personal talk with the agent of the card in the centre, over the card", () => {
    expect(previewSrc).toContain("onChat={openAgentChat}");
    expect(previewSrc).toMatch(/function openAgentChat\(id: string\) \{[\s\S]{0,200}comms\.workChat\.onSelectThread\(\{ kind: "direct", id \}\);\s+go\("chat"\);/);
    expect(previewSrc).toContain('(panel === "terminal" || panel === "chat") && panels.at(-2) === "crew"');
    expect(previewSrc).toContain('if (panel !== "crew" && !overCard) openProfile(undefined);');
  });

  it("has no big text button to the terminal on the home screen", () => {
    expect(previewSrc).not.toMatch(/continueSetup|inspectTerminal/);
  });

  it("the setup terminal: an owner action opens the console once; when the line is live it closes and frees the letters", () => {
    const open = vi.fn();
    const lineLive = vi.fn();
    const setPanels = vi.fn<(update: (stack: string[]) => string[]) => void>();
    let now = { canLink: true, paused: false, reachable: (id: string) => id === "kai", panel: undefined as string | undefined, terminalId: "kai", terminalFrom: "setup" as const, lineLive, open, setPanels };
    const setup = setupTerminal(() => now);
    setup.request("mira");
    expect(open).not.toHaveBeenCalled();
    setup.request("kai");
    expect(open).toHaveBeenCalledWith("kai", "setup");
    now = { ...now, panel: "terminal" };
    setup.request("kai");
    expect(open).toHaveBeenCalledTimes(1);
    setup.onState("live");
    expect(lineLive).toHaveBeenCalledWith("kai");
    expect(setPanels).toHaveBeenCalledTimes(1);
    const close = setPanels.mock.lastCall?.[0];
    if (!close) throw Error("the setup console did not ask to close");
    expect(close(["crew", "terminal"])).toEqual(["crew"]);
    expect(close(["crew"])).toEqual(["crew"]);
    setup.onState("live");
    expect(lineLive).toHaveBeenCalledTimes(1);
  });

  it("the setup terminal waits for the console's owner action too, and never acts when paused or unlinked", () => {
    const open = vi.fn();
    const lineLive = vi.fn();
    const setPanels = vi.fn();
    const base = { reachable: () => true, panel: "terminal", terminalId: "kai", terminalFrom: "chat" as const, lineLive, open, setPanels };
    const setup = setupTerminal(() => ({ ...base, canLink: true, paused: false }));
    setup.onState("owner-action");
    setup.onState("live");
    expect(lineLive).toHaveBeenCalledWith("kai");
    expect(setPanels).not.toHaveBeenCalled();
    setupTerminal(() => ({ ...base, panel: undefined, canLink: true, paused: true })).request("kai");
    setupTerminal(() => ({ ...base, panel: undefined, canLink: false, paused: false })).request("kai");
    expect(open).not.toHaveBeenCalled();
    expect(previewSrc).toMatch(/onOwnerAction: \(id\) => setup\.request\(id\)/);
    expect(previewSrc).toMatch(/onState=\{setup\.onState\}/);
    expect(previewSrc).not.toMatch(/waitingTerminal|function requestTerminalInput|const onConsoleState/);
  });
});

describe("F45: signing in again from the console", () => {
  const account = { id: "s", name: "Claude", provider: "Claude", ownerId: "captain", enabled: true, profileId: "p", machineId: "local" };
  const team = (more: object = {}) => ({
    members: [
      { id: "captain", name: "Cap", role: "Captain", kind: "human" as const },
      { id: "kai", name: "Kai", role: "Engineer", kind: "agent" as const, subscriptionId: "s" },
    ],
    subscriptions: [{ ...account, ...more }],
    machines: [],
  });

  it("opens the sign-in of the agent's own subscription", () => {
    const signIn = vi.fn();
    signInFor(team(), "kai", true, signIn)?.();
    expect(signIn).toHaveBeenCalledWith(account);
    expect(previewSrc).toMatch(/onSignIn=\{signInFor\(directory, terminalId, canLink, signInAgain, server\?\.session\.user\?\.id\)\}/);
  });

  it("is offered for a subscription on another computer too", () => {
    const signIn = vi.fn();
    signInFor(team({ machineId: "far" }), "kai", true, signIn)?.();
    expect(signIn).toHaveBeenCalledWith({ ...account, machineId: "far" });
  });

  it("is not offered to a non-owner, without a profile or a subscription", () => {
    const signIn = vi.fn();
    expect(signInFor(team(), "kai", false, signIn)).toBeUndefined();
    expect(signInFor(team({ profileId: undefined }), "kai", true, signIn)).toBeUndefined();
    expect(signInFor(team(), "nobody", true, signIn)).toBeUndefined();
    // Another person's subscription is signed in again by that person alone.
    expect(signInFor(team({ ownerId: "vasya" }), "kai", true, signIn)).toBeUndefined();
  });
});
