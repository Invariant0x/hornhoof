import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";
import { HullCatalogError, HullChoiceStep, HullPinGate, pinStep } from "../ui/web/onboarding";
import {
  fetchHullCatalog,
  recoverHull,
  selectHull,
  type HullManifest,
  type HullStateResponse,
} from "../ui/web/client";

const KEEL_FIXTURE: HullManifest = {
  id: "keel",
  version: "1.0.0",
  world: "ship",
  builtIn: true,
  name: "Keel",
  localizedNames: { en: "Keel", ru: "Киль", "pt-BR": "Keel" },
  summary:
    "Expedition starter hull with Pilot Cabin 01, three docking airlocks, an open glass bow, and expansion up to 26 modules.",
  localizedSummaries: {
    en: "Expedition starter hull with Pilot Cabin 01, three docking airlocks, an open glass bow, and expansion up to 26 modules.",
    ru: "Стартовый экспедиционный корпус с пилотной кабиной 01, тремя стыковочными шлюзами, открытым стеклянным носом и расширением до 26 отсеков.",
    "pt-BR":
      "Casco inicial de expedição com Cabine Piloto 01, três comportas de acoplagem, proa envidraçada livre e expansão até 26 módulos.",
  },
  starterModule: {
    id: 1,
    code: "01",
    name: "Pilot Cabin",
    key: "pilot-cabin",
    dimensionsMeters: { width: 11.89, depth: 4.54 },
  },
  ports: [
    { id: "port-left", side: "port", label: "Port airlock", key: "port-airlock" },
    { id: "port-starboard", side: "starboard", label: "Starboard airlock", key: "starboard-airlock" },
    { id: "port-aft", side: "aft", label: "Aft corridor airlock", key: "aft-airlock" },
  ],
  bowNoteKey: "open-glass-bow",
  places: [
    { id: "helm-console", kind: "workstation", count: 1, label: "Shared helm console", key: "shared-helm-console" },
    { id: "rest-berths", kind: "rest", count: 2, label: "Crew rest berths", key: "rest-bunks-mats" },
    { id: "compact-galley", kind: "galley", count: 1, label: "Compact galley", key: "compact-galley" },
  ],
  maxModules: 26,
};

const MERIDIAN_FIXTURE: HullManifest = {
  id: "meridian",
  version: "1.0.0",
  world: "ship",
  builtIn: false,
  name: "Meridian",
  localizedNames: { en: "Meridian", ru: "Меридиан", "pt-BR": "Meridiano" },
  summary: "Long-range survey hull with dual aft airlocks.",
  localizedSummaries: {
    en: "Long-range survey hull with dual aft airlocks.",
    ru: "Дальний исследовательский корпус с двумя кормовыми шлюзами.",
    "pt-BR": "Casco de reconhecimento de longo alcance com duas comportas de popa.",
  },
  starterModule: {
    id: 1,
    code: "01-M",
    name: "Survey Bridge",
    dimensionsMeters: { width: 12.4, depth: 5.1 },
  },
  ports: [
    { id: "port-left", side: "port", label: "Port airlock" },
    { id: "port-starboard", side: "starboard", label: "Starboard airlock" },
    { id: "port-aft-1", side: "aft", label: "Aft port airlock" },
    { id: "port-aft-2", side: "aft", label: "Aft starboard airlock" },
  ],
  places: [
    { id: "helm", kind: "workstation", count: 2, label: "Dual helm consoles" },
    { id: "berths", kind: "rest", count: 2, label: "Survey berths" },
  ],
  maxModules: 28,
};

function makeState(overrides: Partial<HullStateResponse> = {}): HullStateResponse {
  return {
    revision: 1,
    status: "matched",
    binding: {
      hullId: "keel",
      hullVersion: "1.0.0",
      hullName: "Keel",
      starterModuleCode: "01",
      portCount: 3,
      placeCount: 4,
      pinnedAtMs: 1_700_000_000_000,
      pinnedBy: "Captain Aria",
    },
    activeHull: KEEL_FIXTURE,
    installedVersion: "1.0.0",
    hulls: [KEEL_FIXTURE],
    requiresChoice: false,
    defaultHullId: "keel",
    invalidManifests: [],
    history: [
      {
        id: "evt-1",
        kind: "pinned",
        atMs: 1_700_000_000_000,
        summary: "Pinned Keel v1.0.0",
        meta: {
          hullId: "keel",
          hullName: "Keel",
          hullVersion: "1.0.0",
          actor: "Captain Aria",
        },
      },
    ],
    ...overrides,
  };
}

describe("directions/ship/hulls", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  test("the only installed hull is pinned without a window; a choice or a name is asked", () => {
    const save = {
      unpinned: true,
      unfinished: false,
      hulls: [KEEL_FIXTURE],
      pending: null,
      askName: false,
      held: false,
      paused: false,
    };
    expect(pinStep(save)).toBe("auto");
    expect(pinStep({ ...save, unpinned: false, unfinished: true })).toBe("auto");
    expect(pinStep({ ...save, unpinned: false })).toBe("none");
    expect(pinStep({ ...save, paused: true })).toBe("none");
    expect(pinStep({ ...save, askName: true })).toBe("name");
    expect(pinStep({ ...save, hulls: [KEEL_FIXTURE, MERIDIAN_FIXTURE] })).toBe("choice");
    expect(pinStep({ ...save, hulls: [] })).toBe("choice");
    // The hull chosen before is gone: the one left is not put in its place.
    expect(pinStep({ ...save, pending: { hullId: "meridian", hullVersion: "1.0.0" } })).toBe("choice");
  });

  test("a failed pinning is one line with a retry", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <HullPinGate enabled owner initialErrorCode="hull_not_found" />
      </LocaleProvider>,
    );
    expect(html).toContain('data-testid="hull-pin-error"');
    expect(html).toContain("Повторить");
    expect(html).not.toContain("hull-pin-gate");
  });

  test("renders catalog error screen with explicit retry and no silent Keel fallback", () => {
    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <HullCatalogError error="Не удалось связаться с реестром корпусов." onRetry={() => {}} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Не удалось загрузить каталог корпусов");
    expect(ruHtml).toContain("Повторить");
    expect(ruHtml).not.toContain("Пилотная кабина");
    expect(ruHtml).not.toContain("F52");
  });

  test("renders multi-hull choice step localized in ru and pt-BR with zero internal IDs", () => {
    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <HullChoiceStep
          hulls={[KEEL_FIXTURE, MERIDIAN_FIXTURE]}
          selectedId="meridian"
          onSelect={() => {}}
          onBack={() => {}}
          onNext={() => {}}
        />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Киль");
    expect(ruHtml).toContain("Меридиан");
    expect(ruHtml).toContain('aria-pressed="true" data-hull-option="meridian"');
    expect(ruHtml).not.toContain("Пилотная кабина");
    expect(ruHtml).not.toContain("F52");

    const ptHtml = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <HullChoiceStep
          hulls={[KEEL_FIXTURE, MERIDIAN_FIXTURE]}
          selectedId="keel"
          onSelect={() => {}}
          onBack={() => {}}
          onNext={() => {}}
        />
      </LocaleProvider>,
    );
    expect(ptHtml).toContain("Meridiano");
    expect(ptHtml).not.toContain("F52");
  });

  test("renders missing hull integrity alert without silent Keel fallback in en, ru, pt-BR", () => {
    const missing = makeState({
      status: "missing",
      binding: {
        hullId: "meridian",
        hullVersion: "1.0.0",
        hullName: "Meridian",
        starterModuleCode: "01-M",
        portCount: 4,
        placeCount: 4,
        pinnedAtMs: 1_700_000_000_000,
        pinnedBy: "Captain Aria",
      },
      activeHull: null,
      installedVersion: null,
      invalidManifests: [{ file: "bad.json", reasonCode: "wrong_world" }],
    });

    const ruHtml = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <View owner hosted initialState={missing} />
      </LocaleProvider>,
    );
    expect(ruHtml).toContain("Файл корпуса исчез");
    expect(ruHtml).toContain("Манифест относится к другому миру");
    expect(ruHtml).toContain("meridian");
    expect(ruHtml).not.toContain("hull-pinned-card");
    expect(ruHtml).not.toContain("Missing hull manifest");
    expect(ruHtml).not.toContain("F52");

    const ptHtml = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <View owner hosted initialState={missing} />
      </LocaleProvider>,
    );
    expect(ptHtml).toContain("O arquivo do casco sumiu");
    expect(ptHtml).toContain("Manifesto pertence a outro mundo");
    expect(ptHtml).not.toContain("hull-pinned-card");
    expect(ptHtml).not.toContain("F52");
  });

  test("client API calls catalog, select, and recover endpoints with expected JSON payloads", async () => {
    const fetchMock = vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      const url = String(input);
      if (url === "/api/directions/ship/hulls/catalog") {
        return new Response(
          JSON.stringify({
            hulls: [KEEL_FIXTURE, MERIDIAN_FIXTURE],
            requiresChoice: true,
            defaultHullId: "keel",
            invalidManifests: [],
          }),
          { status: 200, headers: { "content-type": "application/json" } },
        );
      }
      if (url === "/api/directions/ship/hulls/select" && init?.method === "POST") {
        expect(JSON.parse(String(init.body))).toEqual({
          hullId: "meridian",
          hullVersion: "1.0.0",
          expectedRevision: 0,
        });
        return new Response(JSON.stringify(makeState()), {
          status: 201,
          headers: { "content-type": "application/json" },
        });
      }
      if (url === "/api/directions/ship/hulls/recover" && init?.method === "POST") {
        expect(JSON.parse(String(init.body))).toEqual({
          confirmHullId: "meridian",
          targetHullId: "keel",
          targetHullVersion: "1.0.0",
          expectedRevision: 1,
        });
        return new Response(JSON.stringify(makeState({ revision: 2 })), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }
      throw new Error(`Unexpected request: ${url}`);
    });

    const cat = await fetchHullCatalog();
    expect(cat.requiresChoice).toBe(true);
    expect(cat.hulls).toHaveLength(2);

    await selectHull({ hullId: "meridian", hullVersion: "1.0.0", expectedRevision: 0 });
    const recovered = await recoverHull({
      confirmHullId: "meridian",
      targetHullId: "keel",
      targetHullVersion: "1.0.0",
      expectedRevision: 1,
    });
    expect(recovered.revision).toBe(2);
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });
});
