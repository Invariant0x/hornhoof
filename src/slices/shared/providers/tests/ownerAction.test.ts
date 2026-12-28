import { expect, test, vi } from "vitest";
import { ApiError } from "#api";
import { chatAt, endpoint, OWNER_ACTION_REQUIRED, request } from "../ui/web/client";
import { wording } from "../ui/web/wording";

// Contract 3b (handoff20/URGENT3-STATUS.md): the server's 409 owner_action_required reaches the host
// as it is; any other 409 keeps its localised meaning.
function answer(status: number, body: unknown) {
  return vi.fn(async () => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } }));
}

async function rejection(run: () => Promise<unknown>): Promise<ApiError> {
  const error = await run().then(
    () => undefined,
    (e: unknown) => e,
  );
  expect(error).toBeInstanceOf(ApiError);
  return error as ApiError;
}

test("409 owner_action_required is passed on untranslated; a profile 409 is still words.changed", async () => {
  try {
    vi.stubGlobal("fetch", answer(409, { error: "owner_action_required", kind: "terms" }));
    const owner = await rejection(() => request(endpoint + "/chat", { message: "hi" }));
    expect([owner.status, owner.message]).toEqual([409, "owner_action_required"]);
    expect(OWNER_ACTION_REQUIRED).toBe("owner_action_required");
    // The same through the chat call the inbox and the host use.
    const chat = await rejection(() => chatAt(endpoint, "p1", "привет"));
    expect([chat.status, chat.message]).toEqual([409, "owner_action_required"]);

    vi.stubGlobal("fetch", answer(409, { error: "Профиль изменён", code: "profile_changed" }));
    const changed = await rejection(() => request(endpoint + "/chat", { message: "hi" }));
    expect([changed.status, changed.message]).toEqual([409, wording().changed]);

    vi.stubGlobal("fetch", answer(409, { error: "Операция уже выполняется" }));
    expect((await rejection(() => request(endpoint + "/chat", {}))).message).toBe(wording().busy);
  } finally {
    vi.unstubAllGlobals();
  }
});
