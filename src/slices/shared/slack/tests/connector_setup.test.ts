import { expect, test } from "vitest";
import { connectorFor } from "../ui/web/connector";
import type { Admin, Overview } from "../ui/web/client";

// The owner is the one whose answer has `admin`: Slack gives it to the local owner only.
const admin: Admin = {
  tokenStored: false,
  noFiles: false,
  privateStorage: true,
  links: [],
  channels: [],
  stuck: { incoming: 0, outgoing: 0 },
  unknown: [],
  refused: [],
};
const nothing: Overview = { ready: false, status: "idle", sending: false, app: null, link: { state: "none" } };
const app = { team: "Acme", botName: "Horn", url: "" };
const working: Overview = { ...nothing, ready: true, status: "running", sending: true, app };
const open = () => {};

test("the owner without an app gets a button to begin the setup", () => {
  const found = connectorFor({ ...nothing, admin }, open, "Slack", "Connect Slack");
  expect(found?.state).toBe("setup");
  expect(found?.label).toBe("Connect Slack");
});

test("the owner with an app that does not send yet gets the setup button too", () => {
  for (const v of [
    { ...nothing, app, admin },
    { ...nothing, app, ready: true, status: "running", sending: false, admin },
    { ...working, sending: false, admin },
  ]) {
    expect(connectorFor(v, open, "Slack", "Connect Slack")?.state).toBe("setup");
  }
});

test("one who is not the owner gets nothing before the integration works", () => {
  expect(connectorFor(nothing, open, "Slack", "Connect Slack")).toBeUndefined();
  expect(connectorFor({ ...nothing, app }, open, "Slack", "Connect Slack")).toBeUndefined();
  expect(connectorFor(undefined, open, "Slack", "Connect Slack")).toBeUndefined();
  for (const off of [{ app: null }, { ready: false }, { sending: false }, { status: "token_revoked" }, { status: "idle" }]) {
    expect(connectorFor({ ...working, ...off }, open)).toBeUndefined();
  }
});

test("a working integration stays ready, linked or error as before, for the owner too", () => {
  for (const extra of [{}, { admin }]) {
    expect(connectorFor({ ...working, ...extra }, open, "Slack", "Connect Slack")?.state).toBe("ready");
    const linked: Overview = { ...working, ...extra, link: { state: "linked" } };
    expect(connectorFor(linked, open, "Slack", "Connect Slack")?.state).toBe("linked");
    const down: Overview = { ...working, ...extra, status: "slack_unreachable" };
    expect(connectorFor(down, open, "Slack", "Connect Slack")?.state).toBe("error");
    expect(connectorFor({ ...working, ...extra }, open, "Slack", "Connect Slack")?.label).toBe("Slack");
  }
});

test("the words for the setup button are in three languages", async () => {
  const { words } = await import("../ui/web/copy");
  expect(words.en.connectorSetup).toBe("Connect Slack");
  expect(words.ru.connectorSetup).toBe("Подключить Slack");
  expect(words["pt-BR"].connectorSetup).toBe("Conectar Slack");
});
