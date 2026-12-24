import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import Skills from "../ui/web/view";
import { listProjectSkillBlocks, type SkillsState } from "../ui/web/client";

const sampleState: SkillsState = {
  revision: 1,
  gameId: "hornhoof-ship",
  paused: false,
  catalog: [
    {
      id: "sig-goal-discussion",
      gameId: "hornhoof-ship",
      kind: "signal",
      category: "command",
      title: { en: "Goal discussion opened", ru: "Открыто обсуждение замысла", "pt-BR": "Discussão do objetivo aberta" },
      instruction: { en: "Trigger on goal discussion.", ru: "Срабатывает при обсуждении цели.", "pt-BR": "Dispara ao discutir objetivo." },
      supportsThreshold: false,
      firstOfficerDefault: true,
    },
    {
      id: "cond-unconfirmed-goal",
      gameId: "hornhoof-ship",
      kind: "condition",
      category: "command",
      title: { en: "Goal not yet confirmed", ru: "Цель ещё не утверждена", "pt-BR": "Objetivo ainda não confirmado" },
      instruction: { en: "Only while unconfirmed.", ru: "Только пока цель не утверждена.", "pt-BR": "Apenas enquanto não confirmado." },
      supportsThreshold: false,
      firstOfficerDefault: true,
    },
    {
      id: "act-clarify-and-propose-plan",
      gameId: "hornhoof-ship",
      kind: "action",
      category: "command",
      title: { en: "Clarify scope & draft plan", ru: "Уточнить масштаб и подготовить план", "pt-BR": "Esclarecer escopo e rascunhar plano" },
      instruction: { en: "Clarify scope and propose plan.", ru: "Уточни масштаб и предложи план.", "pt-BR": "Esclareça o escopo e proponha o plano." },
      supportsThreshold: false,
      firstOfficerDefault: true,
    },
    {
      id: "cst-captain-approval",
      gameId: "hornhoof-ship",
      kind: "constraint",
      category: "governance",
      title: { en: "Captain approves tasks & changes", ru: "Задачи и изменения утверждает капитан", "pt-BR": "O capitão aprova tarefas e mudanças" },
      instruction: { en: "Always require captain approval.", ru: "Всегда требуется утверждение капитана.", "pt-BR": "Sempre exigir aprovação do capitão." },
      supportsThreshold: false,
      firstOfficerDefault: true,
    },
  ],
  templates: [
    {
      id: "tpl-first-officer-planning",
      gameId: "hornhoof-ship",
      title: {
        en: "First Officer · Planning & Captain Control",
        ru: "Старпом · Планирование и контроль капитана",
        "pt-BR": "Imediato · Planejamento e controle do capitão",
      },
      summary: {
        en: "Template for a future or hired First Officer.",
        ru: "Шаблон для будущего или нанятого старпома.",
        "pt-BR": "Modelo para futuro ou atual imediato.",
      },
      signal: { blockId: "sig-goal-discussion", gameId: "hornhoof-ship", enabled: true },
      condition: { blockId: "cond-unconfirmed-goal", gameId: "hornhoof-ship", enabled: true },
      action: { blockId: "act-clarify-and-propose-plan", gameId: "hornhoof-ship", enabled: true },
      constraints: [{ blockId: "cst-captain-approval", gameId: "hornhoof-ship", enabled: true }],
      instructionBlocks: [],
    },
  ],
  skills: [],
};

const captainOnlyDirectory: Directory = {
  members: [{ id: "captain", name: "Captain Aria", role: "Captain", kind: "human" }],
  subscriptions: [],
  machines: [{ id: "local", name: "Local", platform: "macOS", online: true }],
};

const crewWithAgentDirectory: Directory = {
  members: [
    { id: "captain", name: "Captain Aria", role: "Captain", kind: "human" },
    { id: "mira", name: "Mira Vance", role: "First Officer", kind: "agent" },
  ],
  subscriptions: [],
  machines: [{ id: "local", name: "Local", platform: "macOS", online: true }],
};

describe("shared/skills view", () => {
  test("never fabricates a fictitious First Officer on clean start without hired agents", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Skills initialState={sampleState} directory={captainOnlyDirectory} owner />
      </LocaleProvider>,
    );
    expect(html).toContain("Skill blocks");
    expect(html).toContain("Unassigned template");
    expect(html).toContain("No agents yet");
    expect(html).not.toContain(">First Officer<");
    expect(html).toContain("Deterministic local check");
    expect(html).toContain("Run local check");
  });

  test("shows real hired crew members when present in directory", () => {
    const withAssigned: SkillsState = {
      ...sampleState,
      skills: [
        {
          id: "sk-guard",
          gameId: "hornhoof-ship",
          name: "Planning Guard",
          description: "Guardrail for planning.",
          agentId: "mira",
          enabled: true,
          builtIn: false,
          signal: { blockId: "sig-goal-discussion", gameId: "hornhoof-ship", enabled: true },
          condition: { blockId: "cond-unconfirmed-goal", gameId: "hornhoof-ship", enabled: true },
          action: { blockId: "act-clarify-and-propose-plan", gameId: "hornhoof-ship", enabled: true },
          constraints: [{ blockId: "cst-captain-approval", gameId: "hornhoof-ship", enabled: true }],
          instructionBlocks: [],
          customInstruction: "",
          updatedAt: 1,
          updatedBy: "captain",
        },
      ],
    };
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Skills initialState={withAssigned} directory={crewWithAgentDirectory} owner />
      </LocaleProvider>,
    );
    expect(html).toContain("Mira Vance");
    expect(html).not.toContain("No agents yet");

    // If Mira is later dismissed, the skill clearly marks her as departed instead of fabricating her.
    const dismissedHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Skills initialState={withAssigned} directory={captainOnlyDirectory} owner />
      </LocaleProvider>,
    );
    expect(dismissedHtml).toContain("Departed agent (mira)");
  });

  test("renders Russian and pt-BR localizations cleanly", () => {
    const ru = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <Skills initialState={sampleState} directory={captainOnlyDirectory} owner />
      </LocaleProvider>,
    );
    expect(ru).toContain("Блоки навыков");
    expect(ru).toContain("Шаблон без назначения");
    expect(ru).toContain("Детерминированная локальная проверка");

    const pt = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <Skills initialState={sampleState} directory={captainOnlyDirectory} owner />
      </LocaleProvider>,
    );
    expect(pt).toContain("Blocos de habilidades");
    expect(pt).toContain("Modelo sem agente");
    expect(pt).toContain("Verificação local determinística");
  });

  test("locks editing controls when company is paused or user is not owner", () => {
    const pausedHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Skills initialState={sampleState} directory={captainOnlyDirectory} paused owner />
      </LocaleProvider>,
    );
    expect(pausedHtml).toContain("Company is paused");

    const guestHtml = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Skills initialState={sampleState} directory={captainOnlyDirectory} owner={false} />
      </LocaleProvider>,
    );
    expect(guestHtml).toContain("Only the captain can change skill blocks.");
  });
});

describe("listProjectSkillBlocks", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  test("returns the enabled unassigned non-builtIn project blocks on 200 OK; an assigned skill reaches its agent through /prompt, not twice", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        new Response(
          JSON.stringify({
            ...sampleState,
            skills: [
              {
                id: "glossary",
                gameId: "hornhoof-ship",
                name: "Glossary",
                description: "Keep terms consistent.",
                agentId: null,
                enabled: true,
                builtIn: false,
                signal: { blockId: "sig-goal-discussion", gameId: "hornhoof-ship", enabled: true },
                condition: { blockId: "cond-unconfirmed-goal", gameId: "hornhoof-ship", enabled: true },
                action: { blockId: "act-clarify-and-propose-plan", gameId: "hornhoof-ship", enabled: true },
                constraints: [{ blockId: "cst-captain-approval", gameId: "hornhoof-ship", enabled: true }],
                instructionBlocks: [{ id: "b1", title: "Rule", text: "Check glossary.", enabled: true }],
                customInstruction: "",
                updatedAt: 1,
                updatedBy: "captain",
              },
              {
                id: "assigned-one",
                gameId: "hornhoof-ship",
                name: "Assigned",
                description: "",
                agentId: "mira",
                enabled: true,
                builtIn: false,
                signal: { blockId: "sig-goal-discussion", gameId: "hornhoof-ship", enabled: true },
                condition: { blockId: "cond-unconfirmed-goal", gameId: "hornhoof-ship", enabled: true },
                action: { blockId: "act-clarify-and-propose-plan", gameId: "hornhoof-ship", enabled: true },
                constraints: [],
                instructionBlocks: [{ id: "b2", title: "Own", text: "Reaches only its agent.", enabled: true }],
                customInstruction: "",
                updatedAt: 1,
                updatedBy: "captain",
              },
              {
                id: "disabled-one",
                gameId: "hornhoof-ship",
                name: "Disabled",
                description: "",
                agentId: null,
                enabled: false,
                builtIn: false,
                signal: { blockId: "sig-goal-discussion", gameId: "hornhoof-ship", enabled: true },
                condition: { blockId: "cond-unconfirmed-goal", gameId: "hornhoof-ship", enabled: true },
                action: { blockId: "act-clarify-and-propose-plan", gameId: "hornhoof-ship", enabled: true },
                constraints: [],
                instructionBlocks: [],
                customInstruction: "",
                updatedAt: 1,
                updatedBy: "captain",
              },
            ],
          }),
          { status: 200, headers: { "content-type": "application/json" } },
        ),
      ),
    );
    const blocks = await listProjectSkillBlocks();
    expect(blocks).toEqual([
      {
        id: "custom-project-glossary",
        label: "Glossary",
        source: "project",
        instruction: "Rule\nCheck glossary.\n\nKeep terms consistent.",
      },
    ]);
  });

  test("propagates 403, 500, and AbortError instead of swallowing failures as []", async () => {
    for (const status of [403, 500]) {
      vi.stubGlobal(
        "fetch",
        vi.fn(async () =>
          new Response(JSON.stringify({ error: `HTTP ${status}` }), {
            status,
            headers: { "content-type": "application/json" },
          }),
        ),
      );
      await expect(listProjectSkillBlocks()).rejects.toMatchObject({ status });
    }
    vi.stubGlobal(
      "fetch",
      vi.fn(async (_url: string, init?: RequestInit) => {
        if (init?.signal?.aborted) throw new DOMException("aborted", "AbortError");
        throw new DOMException("aborted", "AbortError");
      }),
    );
    const ctrl = new AbortController();
    ctrl.abort();
    await expect(listProjectSkillBlocks(ctrl.signal)).rejects.toThrow();
  });
});
