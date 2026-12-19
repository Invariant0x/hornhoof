import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { decideCourseFork, runRouteScout, type PathfindingState } from "../ui/web/client";
import PathfindingView from "../ui/web/view";

function makeState(overrides: Partial<PathfindingState> = {}): PathfindingState {
  return {
    revision: 1,
    phase: "at-fork",
    shipSpeedKmPerSec: 103,
    totalFlightMs: 0,
    totalDistanceKm: 0,
    scoutPostModuleId: 8,
    scoutPostBuilt: false,
    postLostSinceScout: false,
    watchMode: "shared-bridge",
    scoutId: null,
    scoutName: null,
    scoutStatus: "unassigned",
    hiredScouts: [],
    activeLeg: null,
    currentFork: {
      id: "fork-1-kepler-origin",
      index: 1,
      routeNode: "kepler-origin",
      sectorKey: "kepler-origin",
      sectorName: "Kepler Drift Junction · Leg #1",
      distanceMarkerKm: 0,
      scoutReport: null,
      branches: [
        {
          id: "standard-corridor",
          kind: "base-corridor",
          title: "Standard Navigation Corridor",
          destinationNode: "corridor-2-14",
          destinationSectorKey: "inner-beacon",
          destinationSector: "Inner Beacon Basin · Leg #2",
          requiresScoutPost: false,
          available: true,
          isBaseRoute: true,
          confidence: "incomplete",
          eta: { minMinutes: 42, maxMinutes: 62, exactMinutes: null, uncertain: true },
          estimatedDistanceKm: 309000,
          hazardLevel: "unknown",
          hazardSummary: "Unscouted corridor: baseline beacon chart only.",
          findingsSummary: "Uncertain: no scout sweep yet.",
          uncertaintyNote: "Incomplete intel (wide ETA spread, hazard level unverified).",
        },
        {
          id: "fast-drift",
          kind: "fast-drift",
          title: "Direct Gravity Drift",
          destinationNode: "drift-2-14",
          destinationSectorKey: "shear-ridge",
          destinationSector: "Shear Ridge Crossing · Leg #2",
          requiresScoutPost: false,
          available: true,
          isBaseRoute: false,
          confidence: "incomplete",
          eta: { minMinutes: 27, maxMinutes: 46, exactMinutes: null, uncertain: true },
          estimatedDistanceKm: 197760,
          hazardLevel: "unknown",
          hazardSummary: "Unverified short-cut across ridge shear.",
          findingsSummary: "Unknown: dense belt could hide ore pockets.",
          uncertaintyNote: "High uncertainty: fast estimate could stretch by +14 min.",
        },
        {
          id: "scout-bypass",
          kind: "scout-bypass",
          title: "Charted Slipstream Bypass (Scout Post 08)",
          destinationNode: "bypass-2-14",
          destinationSectorKey: "quiet-slipstream",
          destinationSector: "Quiet Slipstream Pocket · Leg #2",
          requiresScoutPost: true,
          available: false,
          isBaseRoute: false,
          confidence: "incomplete",
          eta: { minMinutes: 33, maxMinutes: 49, exactMinutes: null, uncertain: true },
          estimatedDistanceKm: 241020,
          hazardLevel: "unknown",
          hazardSummary: "Locked: requires dedicated Scout Post (module 08).",
          findingsSummary: "Uncharted.",
          uncertaintyNote: "Unavailable without Scout Post (08). Base corridor remains fully passable.",
        },
      ],
    },
    history: [],
    eventLog: [],
    ...overrides,
  };
}

const captainOnly: Directory = {
  machines: [{ id: "local", name: "Local", platform: "macOS", online: true }],
  subscriptions: [],
  members: [{ id: "captain", name: "Captain Aria", kind: "human", role: "Captain" }],
};

describe("worlds/ship/pathfinding view (F59)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  test("renders uncertainty ranges, distinct branch destinations, locks extra branch before Scout Post (08), and never fabricates a scout", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <PathfindingView initialState={makeState()} directory={captainOnly} owner />
      </LocaleProvider>,
    );
    expect(html).toContain("Route scouting &amp; course forks");
    expect(html).toContain("At course fork");
    expect(html).toContain("Shared bridge sensors");
    expect(html).toContain("Inner Beacon Basin · Leg #2");
    expect(html).toContain("Shear Ridge Crossing · Leg #2");
    expect(html).toContain("42–62 min (uncertain)");
    expect(html).toContain("Requires Scout Post (08)");
    expect(html).toContain("Base route · always passable");
    expect(html).not.toContain("F27");
    expect(html).not.toContain("Mira");
  });

  test("renders active transit progress, remaining time, 103 km/s speed without internal IDs, and paused freeze notice", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <PathfindingView
          initialState={makeState({
            phase: "in-transit",
            totalFlightMs: 900_000,
            totalDistanceKm: 92_700,
            activeLeg: {
              decisionId: "dec-1",
              forkId: "fork-1-kepler-origin",
              forkIndex: 1,
              originNode: "kepler-origin",
              originSectorKey: "kepler-origin",
              originSector: "Kepler Drift Junction · Leg #1",
              destinationNode: "drift-2-14",
              destinationSectorKey: "shear-ridge",
              destinationSector: "Shear Ridge Crossing · Leg #2",
              branchId: "fast-drift",
              branchKind: "fast-drift",
              branchTitle: "Direct Gravity Drift",
              startedAtMs: 1_000,
              plannedDurationMs: 1_920_000,
              plannedDistanceKm: 197_760,
              elapsedFlightMs: 900_000,
              remainingFlightMs: 1_020_000,
              traveledDistanceKm: 92_700,
              remainingDistanceKm: 105_060,
              progressPct: 46,
              postLostInTransit: true,
            },
          })}
          paused
          owner
        />
      </LocaleProvider>,
    );
    expect(html).toContain("Active course in progress");
    expect(html).toContain("In transit · paused");
    expect(html).toContain("17:00");
    expect(html).toContain("Ship speed");
    expect(html).toContain("103 km/s");
    expect(html).not.toContain("F27");
    expect(html).toContain("Flight clock is paused");
    expect(html).toContain("Scout Post (08) went offline during transit");
    expect(html).toContain("Skipping forks mid-transit is blocked");
  });

  test("surfaces leg_in_transit, scout_post_required, and inbox errors without swallowing", async () => {
    vi.spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: "Корабль уже на курсе: нельзя перескочить развилку до завершения перелёта",
            code: "leg_in_transit",
          }),
          { status: 409, headers: { "Content-Type": "application/json" } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: "Дополнительная ветка недоступна без поста разведки (отсек 08)",
            code: "scout_post_required",
          }),
          { status: 409, headers: { "Content-Type": "application/json" } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: "Ящик разведчика переполнен",
            code: "inbox_delivery_rejected",
          }),
          { status: 507, headers: { "Content-Type": "application/json" } },
        ),
      );
    await expect(decideCourseFork("fork-1", "fast-drift", "", 1)).rejects.toThrow(/перескочить/i);
    await expect(decideCourseFork("fork-1", "scout-bypass", "", 1)).rejects.toThrow(/отсек 08/i);
    await expect(runRouteScout(1)).rejects.toThrow(/переполнен/i);
  });

  test("localizes game messages, sectors, report and transit fully to ru and pt-BR without translating personal names or leaking F27", () => {
    const richState = makeState({
      phase: "in-transit",
      scoutId: "scout-lena",
      scoutName: "Lena Voss",
      scoutStatus: "active",
      activeLeg: {
        decisionId: "dec-1",
        forkId: "fork-1-kepler-origin",
        forkIndex: 1,
        originNode: "kepler-origin",
        originSectorKey: "kepler-origin",
        originSector: "Kepler Drift Junction · Leg #1",
        destinationNode: "corridor-2-14",
        destinationSectorKey: "inner-beacon",
        destinationSector: "Inner Beacon Basin · Leg #2",
        branchId: "standard-corridor",
        branchKind: "base-corridor",
        branchTitle: "Standard Navigation Corridor",
        startedAtMs: 1_000,
        plannedDurationMs: 3_000_000,
        plannedDistanceKm: 309_000,
        elapsedFlightMs: 1_200_000,
        remainingFlightMs: 1_800_000,
        traveledDistanceKm: 123_600,
        remainingDistanceKm: 185_400,
        progressPct: 40,
        postLostInTransit: false,
      },
      currentFork: {
        ...makeState().currentFork,
        scoutReport: {
          scoutId: "scout-lena",
          scoutName: "Lena Voss",
          scoutedAt: 1000,
          withScoutPost: false,
          confidence: "partial",
          summary: "English server fallback text should not appear in ru/pt-BR",
          inboxLetterId: "ltr-1",
          deduplicated: false,
        },
      },
    });

    const ru = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <PathfindingView initialState={richState} directory={captainOnly} owner />
      </LocaleProvider>,
    );
    expect(ru).toContain("Разведка маршрута и развилки");
    expect(ru).toContain("Стандартный навигационный коридор");
    expect(ru).toContain("Развилка дрейфа Кеплера · Этап №1");
    expect(ru).toContain("Бассейн внутренних маяков · Этап №2");
    expect(ru).toContain("Скорость корабля");
    expect(ru).toContain("Lena Voss");
    expect(ru).toContain("завершил(а) сканирование");
    expect(ru).not.toContain("F27");
    expect(ru).not.toContain("Standard Navigation Corridor");
    expect(ru).not.toContain("Leg #");
    expect(ru).not.toContain("Unscouted corridor");
    expect(ru).not.toContain("English server fallback");

    const pt = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <PathfindingView initialState={richState} directory={captainOnly} owner />
      </LocaleProvider>,
    );
    expect(pt).toContain("Reconhecimento de rota e bifurcações");
    expect(pt).toContain("Corredor padrão de navegação");
    expect(pt).toContain("Junção de Deriva Kepler · Trecho nº 1");
    expect(pt).toContain("Bacia dos Faróis Internos · Trecho nº 2");
    expect(pt).toContain("Velocidade da nave");
    expect(pt).toContain("Lena Voss");
    expect(pt).toContain("concluiu a varredura");
    expect(pt).not.toContain("F27");
    expect(pt).not.toContain("Standard Navigation Corridor");
    expect(pt).not.toContain("Leg #");
    expect(pt).not.toContain("Unscouted corridor");
    expect(pt).not.toContain("English server fallback");
  });
});
