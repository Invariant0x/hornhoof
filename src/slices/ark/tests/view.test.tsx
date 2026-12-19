import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { ApiError } from "#api";
import ArkView from "../ui/web/view";
import { extractErrorCode, type ArkState } from "../ui/web/client";
import { arkCopy, errorMessage, formatJourneyEntry } from "../ui/web/labels";

function sampleState(overrides: Partial<ArkState> = {}): ArkState {
  return {
    revision: 1,
    archiveSeed: 12345,
    phase: "in-transit",
    paused: false,
    core: {
      moduleId: 1,
      code: "01",
      key: "pilot-cabin",
      protected: true,
      detachable: false,
      cryoGalleryBuilt: false,
    },
    berths: {
      capacity: 2,
      occupied: 1,
      available: 1,
    },
    counts: {
      sleeping: 10,
      awake: 1,
      totalLiving: 11,
    },
    activeCrew: [
      {
        id: "captain",
        name: "Captain Aria",
        kind: "captain",
        roleLabel: "Captain",
      },
    ],
    voyage: {
      speedKmPerSec: 103,
      distanceCoveredKm: 1_250_000,
      targetDistanceKm: 4_500_000,
      remainingDistanceKm: 3_250_000,
      progressPct: 27,
      activeFlightMs: 12_135_000,
      destinationKey: "new-horizon-basin",
      destinationDefinedBy: "game",
      nearestTarget: {
        key: "vesper-well",
        distanceKm: 1_800_000,
        remainingKm: 550_000,
        isFinal: false,
      },
      waypoints: [
        { key: "cinder-relay", distanceKm: 750_000, isFinal: false, reached: true },
        { key: "vesper-well", distanceKm: 1_800_000, isFinal: false, reached: false },
        { key: "aurora-shelf", distanceKm: 3_150_000, isFinal: false, reached: false },
        { key: "new-horizon-basin", distanceKm: 4_500_000, isFinal: true, reached: false },
      ],
    },
    colonists: [
      {
        id: "cryo-01",
        podCode: "POD-01",
        name: "Nadia Okafor",
        roleKey: "botanist",
        status: "sleeping",
      },
      {
        id: "cryo-02",
        podCode: "POD-02",
        name: "Kenji Sato",
        roleKey: "medic",
        status: "sleeping",
      },
    ],
    landingSummary: null,
    journeyLog: [
      {
        id: "evt-1",
        slice: "ark",
        kind: "voyage-started",
        atMs: 0,
        atKm: 0,
        summary: "Ark departed",
        meta: { awake: 1, sleeping: 10, totalLiving: 11, destinationKey: "new-horizon-basin" },
      },
      {
        id: "evt-2",
        slice: "ark",
        kind: "awakened",
        atMs: 5000,
        atKm: 412,
        summary: "Awakened Nadia Okafor",
        meta: {
          name: "Nadia Okafor",
          podCode: "POD-01",
          actor: "Captain Aria",
          awake: 2,
          sleeping: 9,
          totalLiving: 11,
        },
      },
      {
        id: "evt-3",
        slice: "ark",
        kind: "waypoint-reached",
        atMs: 9000,
        atKm: 750_000,
        summary: "Passed cinder-relay",
        meta: { waypointKey: "cinder-relay", distanceKm: 750_000 },
      },
    ],
    ...overrides,
  };
}

describe("worlds/ship/ark view and localization", () => {
  it("renders real active captain, cryo pods, berths, and game-defined destination without invented crew or Verify core lock button", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <ArkView initialState={sampleState()} />
      </LocaleProvider>,
    );
    expect(html).toContain("Ark &amp; Cryo-Archive");
    expect(html).toContain("Protected core 01");
    expect(html).toContain("Captain Aria");
    expect(html).toContain("New Horizon Basin");
    expect(html).toContain("Vesper Well");
    expect(html).toContain("Berths: 1 / 2 occupied (1 free)");
    expect(html).not.toContain("Kira Solis");
    expect(html).not.toContain("Tomas Lind");
    expect(html).not.toContain("Verify core lock");
    expect(html).not.toMatch(/\bF26\b|\bF27\b|\bF41\b/);
  });

  it("renders full Russian and Portuguese localization with personal names preserved verbatim", () => {
    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <ArkView initialState={sampleState()} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Ковчег и криоархив");
    expect(ruHtml).toContain("Защищённое ядро 01");
    expect(ruHtml).toContain("Бассейн Нового Горизонта");
    expect(ruHtml).toContain("Колодец Веспер");
    expect(ruHtml).toContain("Captain Aria");
    expect(ruHtml).toContain("Nadia Okafor");
    expect(ruHtml).not.toContain("New Horizon Basin");
    expect(ruHtml).not.toMatch(/\bF26\b|\bF27\b/);

    const ptHtml = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <ArkView initialState={sampleState()} />
      </LocaleProvider>,
    );
    expect(ptHtml).toContain("Arca e Crioarquivo");
    expect(ptHtml).toContain("Núcleo protegido 01");
    expect(ptHtml).toContain("Bacia Novo Horizonte");
    expect(ptHtml).toContain("Nadia Okafor");
    expect(ptHtml).not.toContain("New Horizon Basin");
    expect(ptHtml).not.toMatch(/\bF26\b|\bF27\b/);
  });

  it("localizes structured journey log entries in en, ru, and pt-BR while keeping names intact", () => {
    const log = sampleState().journeyLog;
    const entry = log[1]!;
    expect(formatJourneyEntry(entry, arkCopy.en, "en")).toContain("Nadia Okafor (POD-01) awakened by Captain Aria");
    expect(formatJourneyEntry(entry, arkCopy.ru, "ru")).toContain("Nadia Okafor (POD-01) пробуждён(а) капитаном Captain Aria");
    expect(formatJourneyEntry(entry, arkCopy["pt-BR"], "pt-BR")).toContain("Nadia Okafor (POD-01) desperto(a) por Captain Aria");

    const wp = log[2]!;
    expect(formatJourneyEntry(wp, arkCopy.ru, "ru")).toContain("Релей «Пепел»");
    expect(formatJourneyEntry(wp, arkCopy["pt-BR"], "pt-BR")).toContain("Retransmissor Cinza");
  });

  it("maps ApiError responses to localized error notices including berth and confirmation errors", () => {
    const berthErr = new ApiError(409, "No free berth available (2/2 occupied).");
    const berthCode = extractErrorCode(berthErr);
    expect(berthCode).toBe("no_free_berth");
    expect(errorMessage(arkCopy.ru, berthCode)).toContain("Свободных коек нет");
    expect(errorMessage(arkCopy["pt-BR"], berthCode)).toContain("Não há beliche livre");

    const confirmErr = new ApiError(
      422,
      "Explicit captain confirmation with the matching pod code is required to awaken a colonist.",
    );
    expect(extractErrorCode(confirmErr)).toBe("confirmation_required");
    expect(extractErrorCode(new ApiError(503, "Ark actions are disabled while the ship is paused."))).toBe("paused");
  });

  it("sends confirmed awakening payload with pod code and requestId", async () => {
    const calls: Array<{ url: string; body: string }> = [];
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(input), body: String(init?.body ?? "") });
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
      await client.awakenColonist({
        colonistId: "cryo-01",
        expectedRevision: 1,
        confirmed: true,
        confirmPodCode: "POD-01",
        requestId: "req-1",
      });
      await client.landArk(2, "Touchdown verified");
      expect(calls.map((c) => c.url)).toEqual([
        "/api/worlds/ship/ark/awaken",
        "/api/worlds/ship/ark/land",
      ]);
      expect(JSON.parse(calls[0]!.body)).toMatchObject({
        colonistId: "cryo-01",
        confirmed: true,
        confirmPodCode: "POD-01",
        requestId: "req-1",
      });
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
