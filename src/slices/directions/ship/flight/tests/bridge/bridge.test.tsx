import * as THREE from "three";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { currentLanguage } from "#locale";
import { afterEach, describe, expect, test, vi } from "vitest";
import Bridge, { dispatchChatReply, latestDeckEvents, resolveContact, resolveDeckPick } from "../../ui/web/bridge/Bridge";
import { isHumanContact, type Contact } from "../../ui/web/bridge/communications";
import { Clock, formatFlightDistance, formatFlightTime, odometer, readFlightSeconds } from "../../ui/web/bridge/Console";
import { Dialog, resolvePortrait } from "../../ui/web/bridge/Dialog";
import { tr } from "../../ui/web/bridge/labels";
import { resolvePlan } from "../../ui/web/bridge/plan";
import {
  anchorSimulationClock,
  lifeCorrection,
  seedSimulationTime,
  startingCamera,
  stepSimulationClock,
  syncCrewEvents,
  type CrewFactory,
  type SimulationClock,
  type Yard,
} from "../../ui/web/bridge/orbit";
import { targeting, type Instruction } from "../../ui/web/bridge/targeting";

const stubYard = (): Yard => ({
  plan: resolvePlan(1),
  site: null,
  busy: false,
  open: false,
  toggle: () => {},
  change: () => {},
  connect: () => ({ update: () => {}, dispose: () => {} }),
  construction: () => ({ update: () => {}, dispose: () => {} }),
});

const stubCrew: CrewFactory = () => ({
  mira: {} as never,
  advance: () => {},
  configure: () => {},
  report: () => [],
  command: () => false,
  actors: new Map(),
  seats: () => [],
  exitPoint: () => ({ x: 0, z: 0 }),
  remove: () => {},
});

describe("flight clock and pause contract", () => {
  const originalStorage = globalThis.localStorage;
  afterEach(() => {
    Object.defineProperty(globalThis, "localStorage", { value: originalStorage, configurable: true });
  });

  test("readFlightSeconds reads positive legacy localStorage value and ignores invalid data", () => {
    const store = new Map<string, string>();
    Object.defineProperty(globalThis, "localStorage", {
      configurable: true,
      value: {
        getItem: (key: string) => store.get(key) ?? null,
        setItem: (key: string, val: string) => store.set(key, val),
      },
    });
    expect(readFlightSeconds()).toBe(0);
    store.set("hornhoof.ship.active-seconds.v1", "not-a-number");
    expect(readFlightSeconds()).toBe(0);
    store.set("hornhoof.ship.active-seconds.v1", "-12");
    expect(readFlightSeconds()).toBe(0);
    store.set("hornhoof.ship.active-seconds.v1", "3665.4");
    expect(readFlightSeconds()).toBe(3665.4);
  });

  test("Clock displays the host's seconds and disables pause button when canPause is false", () => {
    const state = startingCamera();
    const html = renderToStaticMarkup(
      createElement(Clock, {
        state,
        paused: true,
        useElapsedSeconds: () => 3661,
        canPause: false,
        toggle: () => {},
      }),
    );
    expect(html).toContain('data-frozen="true"');
    expect(html).toContain('aria-pressed="true"');
    expect(html).toContain("disabled");
    expect(html).toContain(formatFlightTime(3661));
    expect(html).toContain(formatFlightDistance(3661, currentLanguage()));
    // The scene and the route arc take the seconds from the clock, which alone is drawn by a tick.
    expect(state.flightSeconds).toBe(3661);
  });

  test("one who may not pause sees the clock and no button", () => {
    const html = renderToStaticMarkup(
      createElement(Clock, { state: startingCamera(), paused: false, useElapsedSeconds: () => 60 }),
    );
    expect(html).not.toContain("<button");
    expect(html).toContain(formatFlightTime(60));
  });
});

describe("orbit simulation clock and crew events", () => {
  test("stepSimulationClock freezes on pause and caps resume dt after long inactivity", () => {
    const clock = { time: 10, skySeconds: 4, prev: 1000, wasPaused: false };
    stepSimulationClock(clock, 1050, false, true);
    expect(clock.time).toBeCloseTo(10.05, 5);
    expect(clock.skySeconds).toBeCloseTo(4.05, 5);

    // Pause freezes simulation time.
    stepSimulationClock(clock, 2000, true, true);
    expect(clock.time).toBeCloseTo(10.05, 5);
    expect(clock.skySeconds).toBeCloseTo(4.05, 5);

    // First frame after unpause re-anchors without jumping.
    stepSimulationClock(clock, 60_000, false, true);
    expect(clock.time).toBeCloseTo(10.05, 5);

    // Resuming after 10 minutes of background throttling never spends simulation minutes.
    stepSimulationClock(clock, 660_000, false, true);
    expect(clock.time).toBeCloseTo(10.3, 5);
    expect(clock.skySeconds).toBeCloseTo(4.3, 5);
  });

  test("syncCrewEvents calls gather only on changes and freezes on pause", () => {
    const gather = vi.fn((ids: readonly string[]) => ({ joined: [...ids], waiting: [] }));
    const tracker = { meetingKey: "[]" };

    // Initial empty state does not invoke gather.
    expect(syncCrewEvents({ gather }, { paused: false }, tracker)).toBe(false);
    expect(gather).not.toHaveBeenCalled();

    // Paused state blocks gather until resumed.
    expect(
      syncCrewEvents(
        { gather },
        { paused: true, meetingIds: ["mira", "alex"] },
        tracker,
      ),
    ).toBe(false);
    expect(gather).not.toHaveBeenCalled();

    // Unpaused dispatches once.
    expect(
      syncCrewEvents(
        { gather },
        { paused: false, meetingIds: ["mira", "alex"] },
        tracker,
      ),
    ).toBe(true);
    expect(gather).toHaveBeenCalledTimes(1);
    expect(gather).toHaveBeenLastCalledWith(["mira", "alex"]);

    // Repeated frames with same values (new array/object refs) preserve personal movement.
    expect(
      syncCrewEvents(
        { gather },
        { paused: false, meetingIds: ["mira", "alex"] },
        tracker,
      ),
    ).toBe(false);
    expect(gather).toHaveBeenCalledTimes(1);

    // Clearing meetingIds notifies gather([]).
    expect(
      syncCrewEvents(
        { gather },
        { paused: false, meetingIds: [] },
        tracker,
      ),
    ).toBe(true);
    expect(gather).toHaveBeenCalledTimes(2);
    expect(gather).toHaveBeenLastCalledWith([]);
  });
});

describe("contacts, portraits, no-Mira assumptions and real-model chat routing", () => {
  test("F76: the lead chat is the first officer's, not the excluded one's", () => {
    const contact = { role: "Officer", subscription: "Claude", online: true };
    const contacts = { mira: { ...contact, name: "Mira" }, ada: { ...contact, name: "Ada" } };
    expect(resolveContact(contacts, undefined, "ada").leadId).toBe("ada");
    expect(resolveContact(contacts, "mira", "ada")).toMatchObject({ leadId: "ada", activeId: "mira" });
  });

  test("resolveContact uses custom name on mira id, falls back to first contact, and yields none when empty", () => {
    expect(resolveContact({})).toEqual({ leadId: undefined, activeId: undefined, sender: undefined });

    const renamed = resolveContact({
      mira: { name: "Елена", role: "Навигатор", subscription: "Claude", online: true, avatar: 0 },
    });
    expect(renamed.leadId).toBe("mira");
    expect(renamed.activeId).toBe("mira");
    expect(renamed.sender?.name).toBe("Елена");

    const customOnly = resolveContact({
      "officer-7": { name: "Soren", role: "Lead", subscription: "Codex", online: true },
    });
    expect(customOnly.leadId).toBe("officer-7");
    expect(customOnly.activeId).toBe("officer-7");
    expect(customOnly.sender?.name).toBe("Soren");

    // Captain without explicit kind and explicit kind:"human" are excluded from officer/chat routing.
    expect(
      resolveContact({
        captain: { name: "Rowan", role: "Captain", subscription: "No subscription", online: false },
        guest: { name: "Sam", role: "Guest", subscription: "Human", online: true, kind: "human" },
      }),
    ).toEqual({ leadId: undefined, activeId: undefined, sender: undefined });

    const mixed = resolveContact(
      {
        captain: { name: "Rowan", role: "Captain", subscription: "No subscription", online: false },
        guest: { name: "Sam", role: "Guest", subscription: "Human", online: true, kind: "human" },
        "officer-1": { name: "Nova", role: "First Officer", subscription: "Claude", online: true, kind: "agent" },
      },
      "captain",
    );
    expect(mixed.leadId).toBe("officer-1");
    expect(mixed.activeId).toBe("officer-1");
    expect(mixed.sender?.name).toBe("Nova");
    expect(isHumanContact("captain", { name: "Rowan", role: "Captain", subscription: "", online: false })).toBe(true);
    expect(
      isHumanContact("guest", { name: "Sam", role: "Guest", subscription: "", online: false, kind: "human" }),
    ).toBe(true);
    expect(
      isHumanContact("officer-1", { name: "Nova", role: "Lead", subscription: "", online: true, kind: "agent" }),
    ).toBe(false);
  });

  test("resolveDeckPick keeps human crew selectable/movable in 3D without ever opening chat", () => {
    const contacts = {
      captain: { name: "Rowan", role: "Captain", subscription: "No subscription", online: false },
      guest: { name: "Sam", role: "Guest", subscription: "Human", online: true, kind: "human" as const },
      "officer-1": { name: "Nova", role: "Lead", subscription: "Claude", online: true, kind: "agent" as const },
    };

    expect(resolveDeckPick(contacts, "captain", undefined, false)).toEqual({
      controlled: "captain",
      openChat: false,
      mode: "hidden",
    });
    expect(resolveDeckPick(contacts, "captain", "captain", false)).toEqual({
      controlled: "captain",
      openChat: false,
      mode: "hidden",
    });
    expect(resolveDeckPick(contacts, "guest", "guest", true)).toEqual({
      controlled: "guest",
      openChat: false,
      mode: "hidden",
    });
    expect(resolveDeckPick(contacts, "officer-1", undefined, false)).toEqual({
      controlled: "officer-1",
      chatId: "officer-1",
      openChat: false,
      mode: "note",
    });
    expect(resolveDeckPick(contacts, "officer-1", "officer-1", false)).toEqual({
      controlled: "officer-1",
      chatId: "officer-1",
      openChat: true,
      mode: "chat",
    });
  });

  test("resolvePortrait uses initial letter when image is absent instead of fallback female portrait", () => {
    const noImage = resolvePortrait(
      {
        name: "Rowan",
        role: "Captain",
        subscription: "No subscription",
        online: false,
      },
      "/fallback-mira.png",
      true,
    );
    expect(noImage).toEqual({ kind: "letter", letter: "R" });

    const html = renderToStaticMarkup(
      createElement(Dialog, {
        mode: "note",
        change: () => {},
        notice: "",
        reply: () => "",
        portrait: "/fallback-mira.png",
        person: {
          name: "Nova",
          role: "First Officer",
          subscription: "Claude",
          online: true,
          kind: "agent",
        },
        floating: false,
        greeting: true,
        messages: [],
        add: () => {},
      }),
    );
    expect(html).not.toContain("/fallback-mira.png");
    expect(html).toContain(">N</span>");
  });

  test("resolvePortrait supports avatar 0 sprite sheet and avoids empty Mira fallback", () => {
    const avatarZero = resolvePortrait(
      {
        name: "Soren",
        role: "Lead",
        subscription: "Claude",
        online: true,
        image: "/sheet.png",
        avatar: 0,
      },
      "/fallback-mira.png",
      true,
    );
    expect(avatarZero).toEqual({
      kind: "sprite",
      image: "/sheet.png",
      position: "0% 0%",
      size: "500% 500%",
    });

    const explicitPosition = resolvePortrait(
      {
        name: "Amina",
        role: "Analyst",
        subscription: "Codex",
        online: true,
        image: "/sheet.png",
        position: "25% 50%",
        avatar: 0,
      },
      "/fallback-mira.png",
      true,
    );
    expect(explicitPosition).toEqual({
      kind: "sprite",
      image: "/sheet.png",
      position: "25% 50%",
      size: "500% 500%",
    });
  });

  test("Dialog renders generic message placeholder without Mira assumption and renders avatar 0 sprite", () => {
    const html = renderToStaticMarkup(
      createElement(Dialog, {
        mode: "chat",
        change: () => {},
        notice: "",
        reply: () => "",
        portrait: "/fallback.png",
        person: {
          name: "Мира",
          role: "Координатор",
          subscription: "Claude",
          online: true,
          image: "/avatars.png",
          avatar: 0,
        },
        floating: false,
        greeting: true,
        messages: [],
        add: () => {},
      }),
    );
    expect(html).toContain(`placeholder="${tr("Сообщение · ")}Мира…"`);
    expect(html).toContain("background-position:0% 0%");
    expect(html).toContain("background-size:500% 500%");
  });

  test("dispatchChatReply always uses real model when connected in any language and never returns canned reply", async () => {
    const agentReply = vi.fn(() => Promise.resolve("real-model-answer"));
    const order = vi.fn(() => "canned-order");
    const reply = vi.fn(() => "canned-reply");
    const onlineContact = { name: "Alex", role: "Ops", subscription: "Claude", online: true };

    // Even Russian deck-order phrasing goes to real model when connected.
    const answer = await dispatchChatReply({
      activeId: "alex",
      leadId: "mira",
      sender: onlineContact,
      text: "иди в машинное отделение",
      logs: [],
      agentReply,
      order,
      reply,
    });
    expect(answer).toBe("real-model-answer");
    expect(agentReply).toHaveBeenCalledTimes(1);
    expect(order).not.toHaveBeenCalled();
    expect(reply).not.toHaveBeenCalled();

    // If connected agentReply returns undefined, do not fall back to fake canned reply.
    const noCanned = dispatchChatReply({
      activeId: "alex",
      leadId: "mira",
      sender: onlineContact,
      text: "hello",
      logs: [],
      agentReply: () => undefined,
      order,
      reply,
    });
    await expect(noCanned).rejects.toThrow(tr("Нет ответа от сервиса."));
    expect(reply).not.toHaveBeenCalled();

    // Offline contact may still run local deck order, but regular chat never gets canned reply when agentReply is wired.
    const offline = dispatchChatReply({
      activeId: "alex",
      leadId: "mira",
      sender: { ...onlineContact, online: false },
      text: "отдохни",
      logs: [],
      agentReply: () => undefined,
      order,
      reply,
    });
    expect(offline).toBe("canned-order");
    expect(order).toHaveBeenCalledTimes(1);

    const offlineRegularChat = dispatchChatReply({
      activeId: "alex",
      leadId: "mira",
      sender: { ...onlineContact, online: false },
      text: "what is our plan?",
      logs: [],
      agentReply: () => undefined,
      order,
      reply,
    });
    await expect(offlineRegularChat).rejects.toThrow(tr("Нет ответа от сервиса."));
    expect(reply).not.toHaveBeenCalled();

    // Human contacts never dispatch to model, deck order, or canned reply.
    const firstOfficerReply = vi.fn(() => Promise.resolve("should-not-run"));
    const humanBlocked = dispatchChatReply({
      activeId: "captain",
      leadId: "captain",
      sender: { name: "Rowan", role: "Captain", subscription: "No subscription", online: true },
      text: "отдохни",
      logs: [],
      firstOfficerReply,
      agentReply,
      order,
      reply,
    });
    await expect(humanBlocked).rejects.toThrow(tr("Нет ответа от сервиса."));
    expect(firstOfficerReply).not.toHaveBeenCalled();
    expect(agentReply).toHaveBeenCalledTimes(1);
    expect(order).toHaveBeenCalledTimes(1);
    expect(reply).not.toHaveBeenCalled();
  });

  const deckProps = () => ({
    name: "Keel",
    yard: stubYard(),
    navigate: () => {},
    leave: () => {},
    motion: true,
    workingIds: new Set<string>(),
    onTerminal: () => {},
    onProfile: () => {},
    onRoster: () => {},
    onExit: () => {},
    posts: {},
    assign: () => {},
    notice: "",
    crew: stubCrew,
  });

  test("Bridge hides empty Mira portrait when contacts are empty and renders crew invitation", () => {
    const html = renderToStaticMarkup(
      createElement(Bridge, {
        ...deckProps(),
        contacts: {},
        rosterIds: new Set<string>(),
        duty: "idle",
        paused: false,
        setPaused: () => {},
        useElapsedSeconds: () => 120,
        canPause: true,
        radio: () => null,
        summary: () => null,
        reply: () => "",
        portrait: "/mira-portrait.png",
      }),
    );
    expect(html).not.toContain("/mira-portrait.png");
    expect(html).not.toContain("Мира");
    expect(html).toContain(tr("Команда не набрана"));
    expect(html).toContain(tr("Пригласить команду"));
    expect(html).toContain("00:02:00");
    const top = html.match(/<nav[^>]*>(.*?)<\/nav>/s)![1]!;
    expect([...top.matchAll(/<button[^>]*aria-label="([^"]+)"/g)].map(m => m[1]))
      .toEqual([tr("Мостик"), tr("Задачи"), tr("Центр связи"), tr("Команда")]);
    expect(html.indexOf(tr("Верфь"))).toBeGreaterThan(html.indexOf(tr("Пульт мостика")));
  });

  test("Bridge keeps the real officer and chat without a meeting shortcut", () => {
    const html = renderToStaticMarkup(
      createElement(Bridge, {
        ...deckProps(),
        contacts: {
          mira: {
            name: "Кира",
            role: "Штурман",
            subscription: "Codex",
            online: true,
            image: "/faces.png",
            avatar: 0,
          },
        },
        rosterIds: new Set<string>(["mira"]),
        duty: "work",
        paused: false,
        setPaused: () => {},
        useElapsedSeconds: () => 45,
        canPause: true,
        meetingIds: ["mira"],
        radio: () => null,
        summary: () => null,
        reply: () => "",
        portrait: "/mira-portrait.png",
      }),
    );
    expect(html).toContain("КИРА");
    expect(html).not.toMatch(/На совещание|To meeting|Para reunião/);
    expect(html).toContain("background-position:0% 0%");
    expect(html).toContain("background-size:500% 500%");
    expect(html).not.toContain("/mira-portrait.png");
    expect(html).toContain("00:00:45");
  });

  test("Bridge shows only one compact Connect a subscription CTA for local owner with human-only contacts and hides it on overlays/meeting/yard", () => {
    const baseProps = {
      name: "Keel",
      account: { name: "Rowan", owner: true, logout: () => {} },
      connectSubscription: () => {},
      yard: stubYard(),
      navigate: () => {},
      leave: () => {},
      motion: true,
      workingIds: new Set<string>(),
      contacts: {
        captain: { name: "Rowan", role: "Captain", subscription: "No subscription", online: false },
      },
      onTerminal: () => {},
      onProfile: () => {},
      rosterIds: new Set<string>(["captain"]),
      onRoster: () => {},
      onExit: () => {},
      posts: {},
      assign: () => {},
      notice: "No active subscription. Connect a service in Crew to continue.",
      crew: stubCrew,
      duty: "idle" as const,
      paused: false,
      setPaused: () => {},
      useElapsedSeconds: () => 207,
      canPause: true,
      radio: () => null,
      summary: () => null,
      reply: () => "",
      portrait: "/mira-portrait.png",
    };

    const html = renderToStaticMarkup(createElement(Bridge, baseProps));
    expect(html).toContain(tr("Подключить подписку"));
    expect(html.split(tr("Подключить подписку")).length - 1).toBe(1);
    expect(html).not.toContain("/mira-portrait.png");
    expect(html).not.toContain("ROWAN");
    expect(html).not.toContain(tr("Открыть чат"));
    expect(html).not.toContain(tr("Команда не набрана"));
    expect(html).not.toContain(tr("Пригласить команду"));
    expect(html).toContain(`aria-label="${tr("Центр связи")}"`);
    expect(html).not.toContain(`aria-label="${tr("Личный чат · ")}`);

    // Hidden when overlay page is active.
    const withOverlay = renderToStaticMarkup(createElement(Bridge, { ...baseProps, activePage: "crew" }));
    expect(withOverlay).not.toContain(tr("Подключить подписку"));

    // Hidden when meeting is active.
    const withMeeting = renderToStaticMarkup(
      createElement(Bridge, { ...baseProps, meetingIds: ["captain"] }),
    );
    expect(withMeeting).not.toContain(tr("Подключить подписку"));

    // Hidden when yard is open or inspecting/placing in front.
    const withOpenYard = renderToStaticMarkup(
      createElement(Bridge, { ...baseProps, yard: { ...stubYard(), open: true } }),
    );
    expect(withOpenYard).not.toContain(tr("Подключить подписку"));

    const withInspectYard = renderToStaticMarkup(
      createElement(Bridge, { ...baseProps, yard: { ...stubYard(), inspection: { id: 1 } } }),
    );
    expect(withInspectYard).not.toContain(tr("Подключить подписку"));
  });

  test("Bridge hides onboarding controls for invited human without agent privileges and hides CTA once officer connects", () => {
    const invitedHtml = renderToStaticMarkup(
      createElement(Bridge, {
        ...deckProps(),
        account: { name: "Sam", owner: false, logout: () => {} },
        connectSubscription: () => {},
        contacts: {
          captain: { name: "Rowan", role: "Captain", subscription: "No subscription", online: false },
          sam: { name: "Sam", role: "Guest", subscription: "Human", online: true, kind: "human" },
        },
        rosterIds: new Set<string>(["captain", "sam"]),
        duty: "idle",
        paused: false,
        setPaused: () => {},
        useElapsedSeconds: () => 60,
        canPause: false,
        radio: () => null,
        summary: () => null,
        reply: () => "",
        portrait: "/mira-portrait.png",
      }),
    );
    expect(invitedHtml).not.toContain(tr("Подключить подписку"));
    expect(invitedHtml).not.toContain(tr("Команда не набрана"));
    expect(invitedHtml).not.toContain(tr("Пригласить команду"));
    expect(invitedHtml).not.toContain("/mira-portrait.png");
    expect(invitedHtml).not.toContain("ROWAN");
    expect(invitedHtml).not.toContain("SAM");

    const connectedHtml = renderToStaticMarkup(
      createElement(Bridge, {
        ...deckProps(),
        account: { name: "Rowan", owner: true, logout: () => {} },
        connectSubscription: () => {},
        contacts: {
          captain: { name: "Rowan", role: "Captain", subscription: "No subscription", online: false },
          "officer-1": {
            name: "Nova",
            role: "First Officer",
            subscription: "Claude",
            online: true,
            kind: "agent",
          },
        },
        rosterIds: new Set<string>(["captain", "officer-1"]),
        duty: "work",
        paused: false,
        setPaused: () => {},
        useElapsedSeconds: () => 60,
        canPause: true,
        radio: () => null,
        summary: () => null,
        reply: () => "",
        portrait: "/mira-portrait.png",
      }),
    );
    expect(connectedHtml).not.toContain(tr("Подключить подписку"));
    expect(connectedHtml).toContain("NOVA");
    expect(connectedHtml).toContain(">N</span>");
    expect(connectedHtml).not.toContain("/mira-portrait.png");
    expect(connectedHtml).not.toContain("ROWAN");
  });
});

describe("life clock seeding and soft correction", () => {
  const clock = (time: number): SimulationClock => ({ time, skySeconds: 0, prev: 0, wasPaused: false });
  const run = (c: SimulationClock, seconds: number, paused = false) => {
    for (let i = 0; i < seconds * 10; i++) stepSimulationClock(c, 1000 + i * 100, paused, true);
  };

  test("seedSimulationTime keeps a near local day and otherwise takes the server's", () => {
    expect(seedSimulationTime(0, undefined)).toBe(0);
    expect(seedSimulationTime(40, undefined)).toBe(40);
    expect(seedSimulationTime(0, 5000)).toBe(5000);
    expect(seedSimulationTime(4998, 5000)).toBe(4998);
    expect(seedSimulationTime(100, 5000)).toBe(5000);
  });

  test("the first server reading moves a fresh clock forward, later ones never jump", () => {
    const c = clock(0);
    anchorSimulationClock(c, 3000);
    expect(c.time).toBe(3000);
    anchorSimulationClock(c, 2000);
    expect(c.time).toBe(3000);
    expect(c.target).toBe(2000);
  });

  test("within tolerance there is no correction; beyond it the pace changes by at most 20%", () => {
    const c = clock(100);
    c.target = 103;
    expect(lifeCorrection(c, 0.1)).toBe(0);
    c.target = 200;
    expect(lifeCorrection(c, 0.1)).toBeCloseTo(0.02, 9);
    c.target = 0;
    c.catching = false;
    expect(lifeCorrection(c, 0.1)).toBeCloseTo(-0.02, 9);
  });

  test("a lagging clock catches up, a leading one slows down, and neither runs backwards", () => {
    const behind = clock(100);
    anchorSimulationClock(behind, 110);
    behind.time = 100;
    run(behind, 10);
    expect(Math.abs(behind.time - (100 + 10 * 1.2))).toBeLessThan(0.2);

    const ahead = clock(200);
    ahead.target = 190;
    let last = ahead.time;
    for (let i = 0; i < 100; i++) {
      stepSimulationClock(ahead, 1000 + i * 100, false, true);
      expect(ahead.time).toBeGreaterThanOrEqual(last);
      last = ahead.time;
    }
    expect(Math.abs(ahead.time - (200 + 10 * 0.8))).toBeLessThan(0.2);
  });

  test("correction stops at the settle gap and a pause freezes both clocks", () => {
    const c = clock(100);
    c.target = 106;
    run(c, 60);
    expect(c.catching).toBe(false);
    expect(Math.abs(c.target! - c.time)).toBeLessThanOrEqual(1.05);
    const frozen = { time: c.time, target: c.target };
    stepSimulationClock(c, 99_000, true, true);
    stepSimulationClock(c, 99_100, true, true);
    expect(c.time).toBe(frozen.time);
    expect(c.target).toBe(frozen.target);
  });
});

describe("crew hold callback", () => {
  const order = (instruction: Instruction, ok = true) => {
    const calls: [string, boolean][] = [];
    const team = {
      command: () => ok,
      report: () => [],
      actors: new Map(),
    } as unknown as ReturnType<CrewFactory>;
    const canvas = { addEventListener: () => {}, removeEventListener: () => {} } as unknown as HTMLCanvasElement;
    const state = { ...startingCamera(), paused: false };
    const focus = targeting(
      team,
      new THREE.Group(),
      new THREE.PerspectiveCamera(),
      canvas,
      state,
      { select: () => {}, place: () => {}, exit: () => {}, hold: (id, hold) => calls.push([id, hold]) },
      () => {},
    );
    focus.controls.command("ana", instruction);
    return calls;
  };

  test("explicit 3D orders hold the person and resume releases them", () => {
    expect(order({ type: "move", x: 1, z: 2 })).toEqual([["ana", true]]);
    expect(order({ type: "sit", seat: "s1" })).toEqual([["ana", true]]);
    expect(order({ type: "post", roomId: 1 })).toEqual([["ana", true]]);
    expect(order({ type: "rest" })).toEqual([["ana", true]]);
    expect(order({ type: "resume" })).toEqual([["ana", false]]);
  });

  test("refused orders do not hold", () => {
    expect(order({ type: "move", x: 1, z: 2 }, false)).toEqual([]);
  });
});

test("the scene mounted once still acts on agents hired, dismissed or reconnected after mount", () => {
  const agent = (name: string, online = true): Contact => ({ name, role: "Crew", subscription: "Local", online, kind: "agent" });
  const lead = { captain: { name: "Rowan", role: "Captain", subscription: "", online: false }, mira: agent("Nova") };
  const picks: Array<ReturnType<typeof resolveDeckPick>> = [];
  const exits: string[] = [];
  let selected: string | undefined;
  // Each render builds handlers over its own contacts, as Bridge does.
  const render = (contacts: Record<string, Contact>) => ({
    onTalk: (id?: string, moving?: boolean) => {
      const next = resolveDeckPick(contacts, id, selected, moving);
      selected = next.chatId ?? selected;
      picks.push(next);
    },
    onPlace: () => {},
    onExit: (id: string) => {
      if (contacts[id]) exits.push(id);
    },
    onRoster: () => {},
  });
  const handlers = { current: render(lead) };
  const scene = latestDeckEvents(handlers); // what mountOrbit keeps for its lifetime

  // Plan approved: three agents hired without a reload.
  handlers.current = render({ ...lead, ana: agent("Ana"), bo: agent("Bo"), cy: agent("Cy") });
  scene.onTalk("bo");
  scene.onTalk("bo");
  expect(picks).toEqual([
    { controlled: "bo", chatId: "bo", openChat: false, mode: "note" },
    { controlled: "bo", chatId: "bo", openChat: true, mode: "chat" },
  ]);
  // The very first render's handlers would have hidden the hired agent.
  expect(resolveDeckPick(lead, "bo", "bo").mode).toBe("hidden");

  // A subscription change keeps the same id selectable; a dismissed agent no longer exits twice.
  handlers.current = render({ ...lead, ana: agent("Ana", false), cy: agent("Cy") });
  scene.onTalk("ana");
  expect(picks.at(-1)).toEqual({ controlled: "ana", chatId: "ana", openChat: false, mode: "note" });
  scene.onExit("bo");
  scene.onExit("cy");
  expect(exits).toEqual(["cy"]);
});

test("a tick of the server never turns the kilometres back; no time at all starts them over", () => {
  const advance = odometer();
  expect(advance(10.9)).toBe(10.9);
  expect(advance(10)).toBe(10.9);
  expect(advance(11.2)).toBe(11.2);
  expect(advance(0)).toBe(0);
  expect(advance(1)).toBe(1);
});
