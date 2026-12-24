import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider, type Language } from "#locale";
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
    berths: { capacity: 2, occupied: 1, available: 1 },
    counts: { sleeping: 10, awake: 1, totalLiving: 11 },
    activeCrew: [{ id: "captain", name: "Captain Aria", kind: "captain", roleLabel: "Captain" }],
    voyage: { speedKmPerSec: 103, distanceCoveredKm: 5_150_000, activeFlightMs: 50_000_000 },
    colonists: [
      { id: "cryo-01", podCode: "POD-01", name: "Nadia Okafor", roleKey: "botanist", status: "sleeping" },
      { id: "cryo-02", podCode: "POD-02", name: "Kenji Sato", roleKey: "medic", status: "sleeping" },
    ],
    journeyLog: [
      {
        id: "evt-1",
        slice: "ark",
        kind: "voyage-started",
        atMs: 0,
        atKm: 0,
        summary: "Ark departed",
        meta: { awake: 1, sleeping: 10, totalLiving: 11 },
      },
      {
        id: "evt-2",
        slice: "ark",
        kind: "awakened",
        atMs: 5000,
        atKm: 412,
        summary: "Awakened Nadia Okafor",
        meta: { name: "Nadia Okafor", podCode: "POD-01", actor: "Captain Aria", awake: 2, sleeping: 9, totalLiving: 11 },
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

function renderArk(lang: Language, overrides: Partial<ArkState> = {}): string {
  return renderToStaticMarkup(
    <LocaleProvider initial={lang}>
      <ArkView initialState={sampleState(overrides)} />
    </LocaleProvider>,
  );
}

describe("directions/ship/ark view rendering", () => {
  it("renders a simple cryo-archive and active flight without landing, 4.5M target, waypoints, or internal IDs", () => {
    const html = renderArk("en");
    expect(html).toContain("Ark &amp; Cryo-Archive");
    expect(html).toContain("Protected core 01");
    expect(html).toContain("Captain Aria");
    expect(html).toContain("Speed: 103 km/s");
    expect(html).toContain("5,150,000 km");
    expect(html).toContain("13:53:20");
    expect(html).toContain("Berths: 1 / 2 occupied (1 free)");
    expect(html).not.toContain("Landing &amp; Rescued");
    expect(html).not.toContain("4,500,000");
    expect(html).not.toContain("New Horizon Basin");
    expect(html).not.toContain("Vesper Well");
    expect(html).not.toContain("progressbar");
    expect(html).not.toMatch(/\bF26\b|\bF27\b|\bF41\b/);
  });

  it("renders Russian and Portuguese localization with personal names preserved verbatim", () => {
    const ruHtml = renderArk("ru");
    expect(ruHtml).toContain("Ковчег и криоархив");
    expect(ruHtml).toContain("Защищённое ядро 01");
    expect(ruHtml).toContain("Активный полёт");
    expect(ruHtml).toContain("Скорость: 103 км/с");
    expect(ruHtml).toContain("Captain Aria");
    expect(ruHtml).toContain("Nadia Okafor");
    expect(ruHtml).not.toContain("Высадка и спасённые");
    expect(ruHtml).not.toContain("4 500 000");
    expect(ruHtml).not.toMatch(/\bF26\b|\bF27\b|\bF41\b/);

    const ptHtml = renderArk("pt-BR");
    expect(ptHtml).toContain("Arca e Crioarquivo");
    expect(ptHtml).toContain("Núcleo protegido 01");
    expect(ptHtml).toContain("Voo ativo");
    expect(ptHtml).toContain("Velocidade: 103 km/s");
    expect(ptHtml).toContain("Nadia Okafor");
    expect(ptHtml).not.toContain("Pouso e Resgatados");
    expect(ptHtml).not.toMatch(/\bF26\b|\bF27\b|\bF41\b/);
  });

  it("renders deceased and exiled colonists with honest localized status and without Awaken button", () => {
    const colonists = [
      { id: "cryo-01", podCode: "POD-01", name: "Nadia Okafor", roleKey: "botanist", status: "deceased" as const },
      { id: "cryo-02", podCode: "POD-02", name: "Kenji Sato", roleKey: "medic", status: "exiled" as const },
    ];
    for (const lang of ["en", "ru", "pt-BR"] as const) {
      const html = renderArk(lang, { colonists });
      expect(html, lang).toContain(arkCopy[lang].statusDeceased);
      expect(html, lang).toContain(arkCopy[lang].statusExiled);
      expect(html, lang).not.toContain(`>${arkCopy[lang].awakenButton}</button>`);
      const podBlocks = html.match(/data-colonist-id="cryo-0[12]"[\s\S]*?<\/div><\/div>/g) ?? [];
      expect(podBlocks).toHaveLength(2);
      for (const block of podBlocks) {
        expect(block, lang).not.toContain(arkCopy[lang].statusSleeping);
        expect(block, lang).not.toContain(arkCopy[lang].awakenButton);
      }
    }
  });
});

describe("directions/ship/ark localization and client", () => {
  it("localizes structured journey log entries including legacy records across en, ru, and pt-BR", () => {
    const log = sampleState().journeyLog;
    expect(formatJourneyEntry(log[1]!, arkCopy.en, "en")).toContain("Nadia Okafor (POD-01) awakened by Captain Aria");
    expect(formatJourneyEntry(log[1]!, arkCopy.ru, "ru")).toContain("Nadia Okafor (POD-01) пробуждён(а) капитаном Captain Aria");
    expect(formatJourneyEntry(log[1]!, arkCopy["pt-BR"], "pt-BR")).toContain("Nadia Okafor (POD-01) desperto(a) por Captain Aria");
    expect(formatJourneyEntry(log[2]!, arkCopy.en, "en")).toContain("historical sector");
    expect(formatJourneyEntry(log[2]!, arkCopy.ru, "ru")).toContain("архивный сектор");
    expect(formatJourneyEntry(log[2]!, arkCopy["pt-BR"], "pt-BR")).toContain("setor histórico");
  });

  it("maps ApiError responses to localized error notices", () => {
    const berthCode = extractErrorCode(new ApiError(409, "No free berth available (2/2 occupied)."));
    expect(berthCode).toBe("no_free_berth");
    expect(errorMessage(arkCopy.ru, berthCode)).toContain("Свободных коек нет");
    expect(errorMessage(arkCopy["pt-BR"], berthCode)).toContain("Não há beliche livre");
    expect(extractErrorCode(new ApiError(422, "Explicit captain confirmation with the matching pod code is required."))).toBe("confirmation_required");
    expect(extractErrorCode(new ApiError(409, "«Nadia» is no longer in cryo stasis."))).toBe("not_sleeping");
    expect(errorMessage(arkCopy.ru, "not_sleeping")).toContain("криосне");
    expect(errorMessage(arkCopy["pt-BR"], "not_sleeping")).toContain("criogenia");
    expect(extractErrorCode(new ApiError(503, "Ark actions are disabled while the ship is paused."))).toBe("paused");
  });

  it("sends confirmed awakening payload with pod code and requestId without landing endpoint", async () => {
    const calls: Array<{ url: string; body: string }> = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        calls.push({ url: String(input), body: String(init?.body ?? "") });
        return {
          ok: true,
          status: 200,
          headers: new Headers({ "content-type": "application/json" }),
          json: async () => sampleState(),
          text: async () => JSON.stringify(sampleState()),
        };
      }),
    );
    try {
      const client = await import("../ui/web/client");
      expect("landArk" in client).toBe(false);
      await client.awakenColonist({
        colonistId: "cryo-01",
        expectedRevision: 1,
        confirmed: true,
        confirmPodCode: "POD-01",
        requestId: "req-1",
      });
      expect(calls.map((c) => c.url)).toEqual(["/api/directions/ship/ark/awaken"]);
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
