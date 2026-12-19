import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { ApiError } from "#api";
import AwakeningView from "../ui/web/view";
import { extractErrorCode, type AwakeningState } from "../ui/web/client";
import { awakeningCopy, errorMessage } from "../ui/web/labels";

function sampleState(overrides: Partial<AwakeningState> = {}): AwakeningState {
  return {
    revision: 1,
    arkRevision: 2,
    paused: false,
    phase: "in-transit",
    counts: {
      sleeping: 3,
      awake: 1,
      totalLiving: 4,
    },
    berths: {
      capacity: 2,
      occupied: 1,
      available: 1,
    },
    emergency: {
      status: "normal",
      tasksSuspended: false,
      proposedCandidateId: null,
      exhaustionOutcome: null,
    },
    handbook: {
      edition: 2,
      entries: [
        {
          id: "hb-watch-basics",
          builtin: true,
          topicKey: "watch-basics",
          addedBy: "ship",
          addedAtMs: 0,
        },
        {
          id: "hb-custom-1",
          builtin: false,
          title: "Airlock check",
          body: "Inspect inner seal before shift.",
          addedBy: "Captain Aria",
          addedAtMs: 1000,
        },
      ],
    },
    activeCrew: [{ id: "captain", name: "Captain Aria", kind: "captain" }],
    candidates: [
      {
        id: "cryo-01",
        podCode: "POD-01",
        name: "Nadia Okafor",
        roleKey: "botanist",
        dossierKey: "orbital-botany",
        traitKeys: ["methodical", "observant"],
        startingLevel: 1,
        freshMemory: true,
        freshRelations: true,
        handbookAvailable: true,
      },
    ],
    onboardings: [],
    ...overrides,
  };
}

describe("worlds/ship/awakening view and localization", () => {
  it("renders candidate dossier, level 1 fresh profile, and handbook badge in English without internal IDs", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <AwakeningView initialState={sampleState()} />
      </LocaleProvider>,
    );
    expect(html).toContain("Cryo Awakening");
    expect(html).toContain("Nadia Okafor");
    expect(html).toContain("Level 1");
    expect(html).toContain("Fresh memory");
    expect(html).toContain("Fresh relations");
    expect(html).toContain("Shared handbook ed. 2");
    expect(html).not.toMatch(/\bF41\b|\bF26\b|\bF09\b/);
  });

  it("renders full Russian and Portuguese localization for dossiers and emergency states", () => {
    const emergencyState = sampleState({
      counts: { sleeping: 1, awake: 0, totalLiving: 1 },
      berths: { capacity: 2, occupied: 0, available: 2 },
      emergency: {
        status: "tasks-suspended-propose-awakening",
        tasksSuspended: true,
        suspendedTaskCount: 2,
        proposedCandidateId: "cryo-01",
        exhaustionOutcome: null,
      },
    });
    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <AwakeningView initialState={emergencyState} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Пробуждение из криокапсулы");
    expect(ruHtml).toContain("Аварийная автоматика · Задания приостановлены");
    expect(ruHtml).toContain("Сохранено для продолжения после пробуждения: 2 зад.");
    expect(ruHtml).toContain("Nadia Okafor");
    expect(ruHtml).not.toContain("Cryo Awakening");
    expect(ruHtml).not.toMatch(/\bF41\b|\bF26\b/);

    const exhaustedState = sampleState({
      counts: { sleeping: 0, awake: 0, totalLiving: 0 },
      candidates: [],
      emergency: {
        status: "crew-exhausted",
        tasksSuspended: true,
        proposedCandidateId: null,
        exhaustionOutcome: {
          recordedAtMs: 5000,
          atKm: 42_000,
          reasonKey: "no-active-and-no-sleepers",
        },
      },
    });
    const ptHtml = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <AwakeningView initialState={exhaustedState} />
      </LocaleProvider>,
    );
    expect(ptHtml).toContain("Despertar Criogênico");
    expect(ptHtml).toContain("Desfecho de Esgotamento da Tripulação");
    expect(ptHtml).not.toContain("Crew Exhaustion Outcome");
  });

  it("maps ApiError responses to localized awakening error notices", () => {
    const berthCode = extractErrorCode(new ApiError(409, "No free berth available."));
    expect(berthCode).toBe("no_free_berth");
    expect(errorMessage(awakeningCopy.ru, berthCode)).toContain("Свободных коек нет");
    expect(errorMessage(awakeningCopy["pt-BR"], berthCode)).toContain("Não há beliche livre");
    expect(extractErrorCode(new ApiError(409, "No sleeping colonists remain."))).toBe("no_sleepers_remaining");
  });

  it("sends confirm and handbook requests to expected endpoints", async () => {
    const calls: string[] = [];
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      calls.push(String(input));
      return {
        ok: true,
        status: 200,
        headers: new Headers({ "content-type": "application/json" }),
        json: async () => sampleState(),
        text: async () => JSON.stringify(sampleState()),
      };
    });
    vi.stubGlobal("fetch", fetchMock);
    try {
      const client = await import("../ui/web/client");
      await client.confirmAwakening({
        colonistId: "cryo-01",
        confirmPodCode: "POD-01",
        confirmed: true,
        expectedRevision: 1,
        expectedArkRevision: 2,
        requestId: "req-f41",
      });
      await client.addHandbookEntry({ title: "Note", body: "Check seals", expectedRevision: 1 });
      await client.removeHandbookEntry("hb-custom-1");
      expect(calls).toEqual([
        "/api/worlds/ship/awakening/confirm",
        "/api/worlds/ship/awakening/handbook",
        "/api/worlds/ship/awakening/handbook/hb-custom-1",
      ]);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
