import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, test, vi } from "vitest";
import type { Directory } from "@contract";
import { LocaleProvider } from "#locale";
import { transmitSignalReply, type SignalsState } from "../ui/web/client";
import SignalsView from "../ui/web/view";

function makeState(overrides: Partial<SignalsState> = {}): SignalsState {
  return {
    revision: 1,
    antennaModuleId: 7,
    antennaBuilt: false,
    watchMode: "shared-bridge",
    watchActivity: "idle-no-officer",
    activeWatchMs: 0,
    watchCycle: 0,
    watchIntervalMs: 12000,
    parallelBridgeWatch: false,
    channels: [
      { id: "local-beacon", requiresAntenna: false, available: true, parallelWithBridge: false },
      { id: "docking-control", requiresAntenna: false, available: true, parallelWithBridge: false },
      { id: "deep-relay", requiresAntenna: true, available: false, parallelWithBridge: false },
      { id: "distress-band", requiresAntenna: true, available: false, parallelWithBridge: false },
    ],
    dutyOfficerId: null,
    dutyOfficerName: null,
    dutyOfficerStatus: "unassigned",
    hiredOfficers: [],
    radioSilence: false,
    radioSilenceReason: "",
    transmittedCount: 0,
    blockedOutgoingCount: 0,
    signals: [],
    eventLog: [],
    safety: {
      inWorldOnly: true,
      realMessagingEnabled: false,
      emailDeliveryPossible: false,
    },
    ...overrides,
  };
}

const captainOnly: Directory = {
  machines: [{ id: "local", name: "Local", platform: "macOS", online: true }],
  subscriptions: [],
  members: [{ id: "captain", name: "Captain Aria", kind: "human", role: "Captain" }],
};

describe("worlds/ship/signals view (F58)", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  test("shows shared bridge watch before Radio Room (07) is built, no manual scan button, and never fabricates an officer", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <SignalsView initialState={makeState()} directory={captainOnly} owner />
      </LocaleProvider>,
    );
    expect(html).toContain("Comms &amp; external antenna");
    expect(html).toContain("Shared bridge console");
    expect(html).toContain("Watch idle · assign officer");
    expect(html).toContain("In-world only · No real emails or messages");
    expect(html).toContain("No hired agents yet");
    expect(html).not.toContain("Scan channels");
    expect(html).not.toContain("Mira");
  });

  test("shows live parallel antenna watch telemetry, active radio silence banner, and auto-watch badge", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <SignalsView
          initialState={makeState({
            antennaBuilt: true,
            watchMode: "parallel-antenna",
            watchActivity: "running",
            activeWatchMs: 24000,
            watchCycle: 2,
            parallelBridgeWatch: true,
            radioSilence: true,
            radioSilenceReason: "Silent approach",
            dutyOfficerId: "comms-soren",
            dutyOfficerName: "Soren Park",
            dutyOfficerStatus: "active",
            hiredOfficers: [
              {
                id: "comms-soren",
                name: "Soren Park",
                role: "Comms Officer",
                subscriptionId: "sub-1",
                profileId: "prof-1",
                machineId: null,
              },
            ],
            signals: [
              {
                id: "sig-1",
                channel: "deep-relay",
                callsign: "DEEP-RELAY-09",
                subject: "Long-range sector drift bulletin",
                body: "External antenna telemetry frame.",
                severity: "advisory",
                receivedAt: 1000,
                watchCycle: 2,
                autonomous: true,
                status: "drafted",
                proposedReply: {
                  text: "ACK DEEP-RELAY-09",
                  rationale: "Staged under radio silence.",
                  authorId: "comms-soren",
                  authorName: "Soren Park",
                  draftedAt: 1100,
                  inboxLetterId: null,
                  deduplicated: false,
                },
                transmission: null,
              },
            ],
          })}
          owner
        />
      </LocaleProvider>,
    );
    expect(html).toContain("Live watch active");
    expect(html).toContain("Parallel watch with bridge");
    expect(html).toContain("Active watch: 00:24 · 2,472 km · cycle #2");
    expect(html).toContain("Auto watch");
    expect(html).toContain("RADIO SILENCE ACTIVE");
    expect(html).toContain("Drafted by Soren Park");
    expect(html).toContain("Watch draft · local only");
  });

  test("locks transmitted signal UI and suspends watch label when paused", () => {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <SignalsView
          initialState={makeState({
            watchActivity: "running",
            activeWatchMs: 12000,
            watchCycle: 1,
            transmittedCount: 1,
            dutyOfficerId: "comms-soren",
            dutyOfficerName: "Soren Park",
            dutyOfficerStatus: "active",
            signals: [
              {
                id: "sig-tx",
                channel: "local-beacon",
                callsign: "BUOY-04",
                subject: "Sector drift telemetry",
                body: "Drift +0.02 rad.",
                severity: "routine",
                receivedAt: 1000,
                watchCycle: 1,
                autonomous: true,
                status: "transmitted",
                proposedReply: null,
                transmission: {
                  id: "tx-1",
                  channel: "local-beacon",
                  text: "ACK BUOY-04 ORIGINAL",
                  approvedBy: "Captain",
                  transmittedAt: 1500,
                  inWorldOnly: true,
                  externalDelivery: false,
                },
              },
            ],
          })}
          paused
          owner
        />
      </LocaleProvider>,
    );
    expect(html).toContain("Watch paused");
    expect(html).toContain("Transmission is logged and locked");
    expect(html).toContain("ACK BUOY-04 ORIGINAL");
    expect(html).not.toContain("Approve &amp; transmit (in-world)");
  });

  test("surfaces radio silence and repeat-transmit rejections from server without swallowing error", async () => {
    vi.spyOn(globalThis, "fetch")
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: "Включено радиомолчание: любые исходящие сигналы заблокированы",
            code: "radio_silence_active",
          }),
          { status: 409, headers: { "Content-Type": "application/json" } },
        ),
      )
      .mockResolvedValueOnce(
        new Response(
          JSON.stringify({
            error: "Сигнал sig-tx уже передан (tx-1): повторная передача невозможна",
            code: "already_transmitted",
          }),
          { status: 409, headers: { "Content-Type": "application/json" } },
        ),
      );
    await expect(transmitSignalReply("sig-1", undefined, 2)).rejects.toThrow(/радиомолчание/i);
    await expect(transmitSignalReply("sig-tx", "overwrite", 3)).rejects.toThrow(/уже передан/i);
  });

  test("localizes cleanly to ru and pt-BR", () => {
    const ru = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <SignalsView
          initialState={makeState({ watchActivity: "running", activeWatchMs: 12000, watchCycle: 1 })}
          directory={captainOnly}
          owner
        />
      </LocaleProvider>,
    );
    expect(ru).toContain("Отдел связи и внешняя антенна");
    expect(ru).toContain("Общий пульт мостика");
    expect(ru).toContain("Живая вахта активна");

    const pt = renderToStaticMarkup(
      <LocaleProvider initial="pt-BR">
        <SignalsView
          initialState={makeState({ watchActivity: "running", activeWatchMs: 12000, watchCycle: 1 })}
          directory={captainOnly}
          owner
        />
      </LocaleProvider>,
    );
    expect(pt).toContain("Comunicações e antena externa");
    expect(pt).toContain("Console compartilhado da ponte");
    expect(pt).toContain("Plantão ativo");
  });
});
