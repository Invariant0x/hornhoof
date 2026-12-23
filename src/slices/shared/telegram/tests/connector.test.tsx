import { afterEach, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { parseOverview } from "../ui/web/client";
import { connectorFor, readConnector } from "../ui/web/connector";
import { words } from "../ui/web/copy";

afterEach(() => vi.unstubAllGlobals());

const open = () => {};
const working = parseOverview({ ready: true, status: "running", bot: { username: "hornbot" }, link: { state: "none" } });
const linked = parseOverview({
  ready: true,
  status: "running",
  bot: { username: "hornbot" },
  link: { state: "linked", telegramId: 501, linkedAt: 1, topics: 2 },
});

function answer(status: number, body: unknown) {
  vi.stubGlobal("fetch", async () => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } }));
}

test("there is no connector until the integration works", () => {
  expect(connectorFor(undefined, open)).toBeUndefined();
  expect(connectorFor({ ...working, ready: false }, open)).toBeUndefined();
  expect(connectorFor({ ...working, bot: null }, open)).toBeUndefined();
  expect(connectorFor({ ...working, status: "idle" }, open)).toBeUndefined();
  expect(connectorFor({ ...working, status: "token_revoked" }, open)).toBeUndefined();
});

test("a viewer without rights or on an outside address gets no connector", async () => {
  answer(403, { code: "forbidden" });
  await expect(readConnector("/api/shared/telegram", open)).resolves.toBeUndefined();
  answer(403, { error: "external_address" });
  await expect(readConnector("/api/shared/telegram", open)).resolves.toBeUndefined();
  answer(401, { code: "unauthorized" });
  await expect(readConnector("/api/shared/telegram", open)).resolves.toBeUndefined();
});

test("the connector follows the viewer's link and the bot's faults, and the logo is decorative", async () => {
  const ready = connectorFor(working, open);
  expect(ready?.id).toBe("telegram");
  expect(ready?.state).toBe("ready");
  expect(ready?.open).toBe(open);
  expect(connectorFor(linked, open)?.state).toBe("linked");
  expect(connectorFor({ ...working, status: "telegram_unreachable" }, open)?.state).toBe("error");
  expect(connectorFor({ ...working, status: "bot_taken" }, open)?.state).toBe("error");
  for (const copy of Object.values(words)) expect(copy.title).toBe("Telegram");
  const Mark = ready?.Logo;
  expect(Mark && renderToStaticMarkup(<Mark />)).toContain('aria-hidden="true"');
  answer(200, { ready: true, status: "running", bot: { username: "hornbot" }, link: { state: "none" } });
  await expect(readConnector("/api/shared/telegram", open)).resolves.toMatchObject({ id: "telegram", state: "ready" });
});

const admin = {
  tokenStored: false,
  links: [],
  groups: [],
  moved: false,
  lacking: null,
  stuck: { incoming: 0, outgoing: 0 },
  conversations: [],
};
const unset = { ready: true, status: "idle", bot: null, link: { state: "none" } };

test("the local owner always has the connector: setup until the bot works, then as before", () => {
  const owner = parseOverview({ ...unset, admin });
  const setup = connectorFor(owner, open);
  expect(setup?.state).toBe("setup");
  expect(setup?.open).toBe(open);
  expect(setup?.label).toBe(words.en.connectSetup);
  expect(connectorFor({ ...owner, ready: false }, open)?.state).toBe("setup");
  const revoked = parseOverview({ ...unset, status: "token_revoked", bot: { username: "hornbot" }, admin: { ...admin, tokenStored: true } });
  expect(connectorFor(revoked, open)?.state).toBe("setup");
  const working = parseOverview({ ...unset, status: "running", bot: { username: "hornbot" }, admin: { ...admin, tokenStored: true } });
  expect(connectorFor(working, open)?.state).toBe("ready");
  expect(connectorFor(working, open)?.label).toBe("Telegram");
  for (const copy of Object.values(words)) expect(copy.connectSetup).toMatch(/Telegram/);
  expect(new Set(Object.values(words).map((copy) => copy.connectSetup)).size).toBe(3);
});

test("someone who is not the owner gets no connector while the bot does not work", () => {
  expect(connectorFor(parseOverview(unset), open)).toBeUndefined();
  expect(connectorFor(parseOverview({ ...unset, status: "token_revoked", bot: { username: "hornbot" } }), open)).toBeUndefined();
});

test("the owner on an outside address gets no connector: the server refuses the overview", async () => {
  answer(403, { error: "external_address" });
  await expect(readConnector("/api/shared/telegram", open)).resolves.toBeUndefined();
});
