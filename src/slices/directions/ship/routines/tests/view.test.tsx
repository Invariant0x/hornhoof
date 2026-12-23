import type { LifeEvent, LifeSnapshot } from "@contract";
import type { LifePersonWithProfile, LifeSnapshotWithProfiles } from "../contract/life";
import { LocaleProvider, type Language } from "#locale";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, test, vi } from "vitest";
import { createFeed, type FeedState } from "../ui/web/feed";
import { eventKeys, eventText, furnitureName, say, shipClock } from "../ui/web/labels";
import { ApiError } from "#api";
import { actionErrorText, AgentBlock, Character, LifePanel } from "../ui/web/view";

const person = (over: Partial<LifePersonWithProfile> = {}): LifePersonWithProfile => ({
  id: "m0",
  name: "Ada",
  traits: { patience: 2, tidiness: 5, sociability: 3, chronotype: "late", drink: "cocoa", habits: ["own-mug", "night-snack"] },
  needs: { energy: 80, nourishment: 10, social: 50, comfort: 60 },
  room: 1,
  holding: "mug-01-0",
  activity: "drink",
  motive: "motive.thirsty",
  step: { kind: "go", room: 1, surface: "01-stove", since: 1, until: 5 },
  ...over,
});
const second: LifeSnapshot["surfaces"][number] = { id: "10-table", room: 10, kind: "table", slots: [[0, 0, 1]], approach: [0, 0], seats: [] };
const life = (over: Partial<LifeSnapshotWithProfiles> = {}): LifeSnapshotWithProfiles => ({
  revision: 4,
  seconds: 600,
  paused: false,
  initiative: true,
  people: [person(), person({ id: "m1", name: "Bo", activity: "hold", holding: undefined, step: undefined })],
  items: [
    { id: "mug-01-0", kind: "mug", home: "01-shelf", owner: "m0", state: "full", at: { person: "m0" } },
    { id: "plate-01-0", kind: "plate", home: "01-shelf", state: "dirty", at: { surface: "01-table", slot: 1 } },
  ],
  surfaces: [
    { id: "01-shelf", room: 1, kind: "shelf", slots: [[0, 0, 1]], approach: [0, 0], seats: [] },
    { id: "01-table", room: 1, kind: "table", furniture: 2, slots: [[0, 0, 1], [1, 0, 1]], approach: [0, 0], seats: ["tea", "break"] },
  ],
  goods: { tea: 3, cocoa: 0, rations: 9, reserve: 40, order: 72 },
  social: { surface: "01-table", room: 1 },
  events: [
    { at: 1200, who: "m0", key: "item.washed", item: "mug-01-0", room: 1 },
    { at: 1300, who: "m1", key: "chat.line", params: { topic: 3, with: "m0" }, room: 1 },
  ],
  initiatives: [
    { id: "init-1", by: "m0", code: 2, reason: "route", from: null, to: { code: 2, room: 1, x: 5, y: -3, turn: 0 }, gain: 14.4, at: 900, state: "done" },
    { id: "init-0", by: "m1", code: 3, reason: "social", from: null, to: { code: 3, room: 10, x: 1, y: 1, turn: 0 }, gain: 1, at: 100, state: "reverted" },
  ],
  ...over,
});
const owner = { owner: true, initiative: () => {}, hold: () => {}, revert: () => {}, muster: () => {}, clear: () => {} };
const guest = { ...owner, owner: false };
const render = (language: Language, node: React.ReactNode) =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);

describe("panel rendering", () => {
  test.each([
    ["en", "Crew life", "Having a drink", "Revert", "Crew may rearrange furniture"],
    ["ru", "Жизнь экипажа", "Пьёт", "Вернуть", "Экипаж может переставлять мебель"],
    ["pt-BR", "Vida da tripulação", "Bebendo", "Desfazer", "A tripulação pode mudar os móveis"],
  ] as const)("%s shows people, items, stores, journal and owner controls", (language, title, drinking, revert, sw) => {
    const html = render(language, <LifePanel life={life()} language={language} actions={owner} />);
    for (const text of [title, drinking, revert, sw, "Ada", "Bo", "09:10", "40"]) expect(html).toContain(text);
    expect(html).toContain("role=\"meter\"");
    expect(html).not.toMatch(/\b(?:motive|activity|kind|state|event)\.[a-z]/);
    expect(html).not.toContain("undefined");
  });

  test("every person in the full panel carries a compact character block", () => {
    for (const [language, text] of [["en", "night owl"], ["ru", "сова"], ["pt-BR", "noturno"]] as const) {
      const html = render(language, <LifePanel life={life()} language={language} actions={guest} />);
      expect(html.match(/aria-label="(?:Patience|Терпение|Paciência): 2\/5"/g)).toHaveLength(2);
      expect(html).toContain(text);
    }
    expect(render("en", <LifePanel life={life()} language="en" actions={guest} />)).toContain("own mug, night snacks");
  });

  test("an item row is name + state, then one line with owner and place; the character is one line", () => {
    const html = render("pt-BR", <LifePanel life={life()} language="pt-BR" actions={guest} />);
    const row = html.match(/<li data-state="dirty">(.*?)<\/li>/)?.[1] ?? "";
    const order = ["itemName", "itemState", "itemWhere"].map((c) => row.indexOf(c));
    expect(order.every((n) => n >= 0)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
    expect(row).toContain("comum · local: mesa");
    expect(html.match(/class="[^"]*line[^"]*"/g)).toHaveLength(2);
    expect(html).not.toContain("<dl>"); // the long character block is only for the member card
  });

  test.each([
    ["en", "General muster", "Muster: Pilot cabin", "Evacuation: Living Quarters", "All clear", "brought Bo a drink", "reached a safe room"],
    ["ru", "Общий сбор", "Сбор: Пилотная кабина", "Эвакуация: Жилой блок", "Отбой", "принёс(ла) напиток: Bo", "добрался(лась) до безопасного отсека"],
    ["pt-BR", "Chamada geral", "Chamada: Cabine de pilotagem", "Evacuação: Bloco Residencial", "Fim do alarme", "levou uma bebida a Bo", "chegou a um compartimento seguro"],
  ] as const)("%s: muster button for the owner, alarm banner with the all-clear, relations and help in the journal", (language, _muster, button, banner, clear, help, safe) => {
    const snapshot = life({
      surfaces: [...life().surfaces, second],
      alarm: { id: 3, rooms: [10], safe: 1, reason: "muster", by: "Captain" },
      people: [person({ relations: [{ with: "m1", affinity: 62, helped: 3 }, { with: "m2", affinity: -35, helped: 0 }] }), person({ id: "m1", name: "Bo", activity: "evacuate", motive: "motive.evacuate" })],
      events: [
        { at: 100, who: "m0", key: "help.drink", params: { with: "m1" }, room: 1 },
        { at: 120, who: "m1", key: "evacuation.safe", room: 1 },
      ],
    });
    const owned = render(language, <LifePanel life={snapshot} language={language} actions={owner} />);
    for (const text of [banner, clear, help, safe, "+62", "-35", "3×"]) expect(owned).toContain(text);
    // Room 10 is under alarm and the pilot cabin is the only room left: it cannot be mustered too.
    expect(owned).not.toContain(button);
    expect(owned).toContain('role="alert"');
    const guestHtml = render(language, <LifePanel life={snapshot} language={language} actions={guest} />);
    expect(guestHtml).toContain(banner);
    expect(guestHtml).not.toContain(clear);
    expect(guestHtml).not.toContain(button);
    // Nothing in force: no banner, and the muster button of a room under evacuation is hidden.
    const calm = render(language, <LifePanel life={life({ surfaces: [...life().surfaces, second] })} language={language} actions={owner} />);
    expect(calm).not.toContain('role="alert"');
    expect(calm).toContain(button);
    // A ship with one built room has nowhere to gather: no muster button at all.
    const alone = render(language, <LifePanel life={life()} language={language} actions={owner} />);
    expect(alone).not.toContain(button);
    expect(alone).not.toMatch(/(?:Muster|Сбор|Chamada): /);
  });

  test.each([
    ["en", "Character at work"],
    ["ru", "Характер в работе"],
    ["pt-BR", "Personalidade no trabalho"],
  ] as const)("%s: the agent block shows the compiled text verbatim and nothing when empty", (language, title) => {
    const text = "Header (tone only)\nPatience 2/5; close to Chen";
    const html = render(language, <AgentBlock text={text} language={language} />);
    expect(html).toContain(title.replace("'", "&#x27;"));
    expect(html).toContain("Header (tone only)\nPatience 2/5; close to Chen");
    expect(render(language, <AgentBlock text="" language={language} />)).toBe("");
  });

  test("only the owner sees the switch, hold and revert buttons", () => {
    const own = render("en", <LifePanel life={life()} language="en" actions={owner} />);
    const other = render("en", <LifePanel life={life()} language="en" actions={guest} />);
    expect(own).toContain("Crew may rearrange furniture");
    expect(own).toContain(">Revert<");
    expect(own).toContain(">Release<"); // m1 is on hold
    expect(own).toContain(">Hold<");
    for (const hidden of ["Crew may rearrange furniture", ">Revert<", ">Hold<", ">Release<"]) expect(other).not.toContain(hidden);
    expect(other).toContain("Reverted"); // the history stays readable for everybody
  });

  test("the pause, the meeting place and the empty states are shown", () => {
    const html = render("en", <LifePanel life={life({ paused: true })} language="en" actions={guest} />);
    expect(html).toContain("Paused");
    expect(html).toContain("Meeting place: table · Pilot cabin");
    const bare = render("en", <LifePanel life={life({ people: [], events: [], initiatives: [], social: undefined })} language="en" actions={guest} />);
    for (const text of ["Nobody is aboard yet.", "Quiet so far.", "The crew has not moved anything.", "Not chosen yet"]) expect(bare).toContain(text);
  });

  test("a failed load shows an alert with a retry button and keeps the last snapshot visible", () => {
    const failed = render("en", <LifePanel language="en" actions={guest} error="Network down" retry={() => {}} />);
    expect(failed).toContain('role="alert"');
    expect(failed).toContain("Network down");
    expect(failed).toContain(">Retry<");
    const stale = render("ru", <LifePanel life={life()} language="ru" actions={guest} error="Сеть недоступна" retry={() => {}} />);
    expect(stale).toContain("Сеть недоступна");
    expect(stale).toContain("Ada");
    expect(render("pt-BR", <LifePanel language="pt-BR" actions={guest} />)).toContain("Carregando a vida da tripulação…");
  });
});

describe("member character block", () => {
  const names = { person: (id: string) => id, item: (id: string) => id, surface: (id: string) => id };
  test("shows traits as dots, rhythm, drink, habits, activity, motive and what is in hand", () => {
    const html = render("en", <Character person={person()} language="en" names={names} />);
    expect(html).toContain('aria-label="Patience: 2/5"');
    expect(html).toContain('aria-label="Tidiness: 5/5"');
    for (const text of ["night owl", "cocoa", "own mug, night snacks", "Having a drink — wants a drink", "mug-01-0"]) expect(html).toContain(text);
    expect(render("ru", <Character person={person()} language="ru" names={names} />)).toContain("сова");
    expect(render("pt-BR", <Character person={person()} language="pt-BR" names={names} />)).toContain("noturno");
  });
  test("a member who has not appeared yet gets a plain explanation", () => {
    expect(render("en", <Character language="en" names={names} />)).toContain("has not appeared aboard yet");
  });

  test.each([
    ["en", "Biography &amp; individuality", "Development", "Level 3", "XP history (2)", "Maximum level", "subgoal milestone", "subgoal closed", "difficulty 7/10"],
    ["ru", "Биография и индивидуальность", "Развитие", "Уровень 3", "История начислений (2)", "Максимальный уровень", "веха подцели", "закрытие подцели", "сложность 7/10"],
    ["pt-BR", "Biografia e individualidade", "Desenvolvimento", "Nível 3", "Histórico de XP (2)", "Nível máximo", "marco da meta", "meta concluída", "complexidade 7/10"],
  ] as const)("%s: renders F05 biography/memory and F09 progress/history and max-level without next-level bar", (language, bioTitle, devTitle, lvl3, historyTitle, maxText, milestoneText, closedText, diffText) => {
    const rich = person({
      biography: {
        origin: "orbital-dock",
        motivation: "map-quiet-routes",
        temperament: "steady",
        wardrobeStyle: "field",
        joinedAt: 0,
        memory: [
          { id: "m1", at: 600, kind: "decision", key: "memory.task_done", title: "Plot course" },
          { id: "m2", at: 900, kind: "milestone", key: "memory.level_up", level: 3 },
        ],
      },
      progress: {
        level: 3,
        tier: 2,
        xp: 280,
        acceptedTasks: 4,
        levelFloorXp: 250,
        nextLevelXp: 450,
        xpInLevel: 30,
        xpToNext: 170,
        history: [
          { id: "t1", at: 600, xp: 70, poolXp: 70, reason: "task_lead", difficulty: "standard", difficultyLevel: 7, taskTitle: "Plot course", goalTitle: "Nav", participants: ["m0", "m1"], capped: false },
          { id: "g1", at: 700, xp: 90, poolXp: 90, reason: "subgoal_completed", difficulty: "milestone", goalId: "g1", goalTitle: "Nav", participants: ["m0", "m1"], capped: false },
        ],
      },
    });
    const cardNames = { person: (id: string) => (id === "m0" ? "Ada" : id === "m1" ? "Bo" : id), item: (id: string) => id, surface: (id: string) => id };
    const html = render(language, <Character person={rich} language={language} names={cardNames} />);
    for (const text of [bioTitle, devTitle, lvl3, historyTitle, "Plot course", "Ada, Bo", closedText, diffText]) expect(html).toContain(text);
    expect(html).not.toContain(`${milestoneText} · ${closedText}`);
    const subgoalLi = html.match(/<li><span>\+90 XP.*?<\/li>/)?.[0] ?? "";
    expect(subgoalLi).toContain("Nav");
    expect(subgoalLi.match(/Nav/g)).toHaveLength(1);
    expect(html).toContain('role="progressbar"');
    const panelHtml = render(language, <LifePanel life={life({ people: [rich] })} language={language} actions={guest} />);
    expect(panelHtml).toContain("280 XP");

    const maxPerson = person({
      progress: {
        level: 10,
        tier: 4,
        xp: 2950,
        acceptedTasks: 30,
        levelFloorXp: 2700,
        xpInLevel: 250,
        history: rich.progress!.history,
      },
    });
    const maxHtml = render(language, <Character person={maxPerson} language={language} names={names} />);
    expect(maxHtml).toContain(maxText);
    expect(maxHtml).toContain("2950 XP");
    expect(maxHtml).not.toContain('role="progressbar"');
  });
});

describe("messages", () => {
  const names = { person: (id: string) => (id === "m0" ? "Ada" : "Bo"), item: () => "mug", surface: () => "sink" };
  test("every event key the server emits has text in all three languages", () => {
    const emitted = [
      "item.washed", "item.left", "tidy.done", "chat.line.0", "chat.line.7", "chat.line.8", "chat.line.9", "chat.missed", "wait.gaveup", "goods.empty",
      "goods.restocked", "eat.basic", "work.interrupt", "work.break", "work.resume", "social.set", "rearrange.done", "rearrange.blocked", "rearrange.reverted",
    ];
    for (const key of emitted) expect(eventKeys, key).toContain(key);
    for (const language of ["en", "ru", "pt-BR"] as const) {
      for (const key of emitted) {
        const params = { topic: 1, with: "m1", surface: "x", goods: "tea", code: 2, gain: 9, tea: 1, cocoa: 2, rations: 3, reserve: 4 };
        const k = key.replace(/\.\d$/, "");
        const text = eventText(language, { at: 0, who: "m0", key: k, params, item: "mug-01-0" } as LifeEvent, names);
        expect(text, `${language} ${key}`).not.toMatch(/\{\w+\}/);
        expect(text.length).toBeGreaterThan(5);
      }
    }
  });
  test("furniture is named, not numbered, in the journal and the initiative list", () => {
    const en = eventText("en", { at: 0, who: "m0", key: "rearrange.done", params: { code: 2, gain: 14 } }, names);
    expect(en).toBe("Ada moved the pilot table (saves ≈14 m)");
    expect(eventText("ru", { at: 0, who: "m0", key: "rearrange.reverted", params: { code: 2 } }, names)).toContain("стол в рубке");
    expect(eventText("pt-BR", { at: 0, who: "m0", key: "rearrange.blocked", params: { code: 2 } }, names)).toContain("mesa da cabine");
    expect(furnitureName("en", 99)).toBe("furniture #99");
    const html = render("ru", <LifePanel life={life()} language="ru" actions={guest} />);
    expect(html).toContain("стол в рубке");
    expect(html).not.toContain("#2");
  });

  test("an unknown server key degrades to itself, and the ship clock matches 07:00 + 6x", () => {
    expect(eventText("en", { at: 0, who: "m0", key: "future.thing" }, names)).toBe("future.thing");
    expect(say("en", "no.such")).toBe("no.such");
    expect(shipClock(0)).toBe("07:00");
    expect(shipClock(600)).toBe("08:00");
    expect(shipClock(1050)).toBe("08:45");
    expect(shipClock(14400)).toBe("07:00");
  });
});

describe("snapshot feed", () => {
  test("a failed poll keeps the last snapshot, reports the error and the next poll recovers", async () => {
    const states: FeedState[] = [];
    const load = vi
      .fn()
      .mockResolvedValueOnce(life({ revision: 1 }))
      .mockRejectedValueOnce(new Error("Network down"))
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce(life({ revision: 2 }));
    const feed = createFeed("/api/directions/ship/routines", load, (s) => states.push(s));
    await feed.poll();
    expect(load).toHaveBeenLastCalledWith("/api/directions/ship/routines");
    await feed.poll();
    expect(states.at(-1)?.error).toBe("Network down");
    expect(states.at(-1)?.snapshot?.revision).toBe(1);
    await feed.poll(); // 204: nothing changed, the error is cleared
    expect(load).toHaveBeenLastCalledWith("/api/directions/ship/routines?since=1");
    expect(states.at(-1)?.error).toBeUndefined();
    expect(states.at(-1)?.snapshot?.revision).toBe(1);
    await feed.poll();
    expect(states.at(-1)?.snapshot?.revision).toBe(2);
  });
  test("polls never overlap and a stopped feed stays silent", async () => {
    let release: (v: LifeSnapshot) => void = () => {};
    const load = vi.fn(() => new Promise<LifeSnapshot>((resolve) => (release = resolve)));
    const publish = vi.fn();
    const feed = createFeed("/x", load, publish);
    const first = feed.poll();
    await feed.poll();
    expect(load).toHaveBeenCalledTimes(1);
    feed.stop();
    release(life());
    await first;
    expect(publish).not.toHaveBeenCalled();
  });
  test("an adopted action result moves the revision forward", async () => {
    const load = vi.fn().mockResolvedValue(undefined);
    const feed = createFeed("/x", load, () => {});
    feed.adopt(life({ revision: 9 }));
    await feed.poll();
    expect(load).toHaveBeenCalledWith("/x?since=9");
  });
});

describe("action errors", () => {
  test.each([
    ["en", { muster: "Nowhere to evacuate to", paused: "The ship is paused", none: "There is no alarm", captain: "Captain only", other: "The captain's order was not accepted" }],
    ["ru", { muster: "Некуда эвакуироваться: нет другого отсека", paused: "Корабль на паузе", none: "Тревоги нет", captain: "Только капитан", other: "Распоряжение не принято" }],
    ["pt-BR", { muster: "Não há para onde evacuar", paused: "A nave está em pausa", none: "Não há alarme", captain: "Só o capitão", other: "A ordem não foi aceita" }],
  ] as const)("%s: the status and the action choose the text, one language only", (language, want) => {
    const server = "Собраться некуда: нет другого помещения";
    const texts = [
      [actionErrorText(new ApiError(422, server), "/muster", language), want.muster],
      [actionErrorText(new ApiError(409, "Игра на паузе: общий сбор объявить нельзя"), "/muster", language), want.paused],
      [actionErrorText(new ApiError(409, "Игра на паузе: отбой дать нельзя"), "/muster/clear", language), want.paused],
      [actionErrorText(new ApiError(409, "Тревоги нет"), "/muster/clear", language), want.none],
      [actionErrorText(new ApiError(403, "Доступ закрыт"), "/hold", language), want.captain],
      [actionErrorText(new ApiError(500, "x"), "/hold", language), want.other],
      [actionErrorText(new Error("network"), "/muster", language), want.other],
    ] as const;
    for (const [got, expected] of texts) {
      expect(got).toContain(expected);
      expect(got).not.toContain(" / ");
      if (language !== "ru") expect(got).not.toMatch(/[А-Яа-я]/);
    }
  });
});

describe("Russian memory labels", () => {
  test("uses natural gender-neutral phrasing without slash suffixes", () => {
    const keys = [
      "memory.friends",
      "memory.cooled",
      "memory.helped",
      "memory.was_helped",
      "memory.rearranged",
      "memory.evacuated",
    ] as const;
    for (const key of keys) {
      const text = say("ru", key, { with: "Ада" });
      expect(text).not.toMatch(/\(лась\)|\(ла\)|\(а\)/);
      expect(text).not.toContain("(");
    }
    expect(say("ru", "memory.friends", { with: "Ада" })).toBe("Новая дружба · Ада");
    expect(say("ru", "memory.cooled", { with: "Ада" })).toBe("Охлаждение в общении · Ада");
    expect(say("ru", "memory.helped", { with: "Ада" })).toBe("Помощь коллеге · Ада");
    expect(say("ru", "memory.was_helped", { with: "Ада" })).toBe("Поддержка от коллеги · Ада");
    expect(say("ru", "memory.rearranged")).toBe("Перестановка мебели на борту");
    expect(say("ru", "memory.evacuated")).toBe("Переход в безопасный отсек при эвакуации");
  });
});
