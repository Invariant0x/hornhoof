import { messengerError } from "#controls";
import { afterEach, expect, test, vi } from "vitest";
import { errorCode } from "#api";
import { client } from "../ui/web/client";
import { words } from "../ui/web/copy";

afterEach(() => vi.unstubAllGlobals());

/** Every refusal the server of the slice can give (logic/api.rs and the link rules of logic/model.rs). */
const REFUSALS = [
  "bad_request",
  "bot_not_admin",
  "bot_taken",
  "chat_gone",
  "forbidden",
  "membership_unavailable",
  "nick_invalid",
  "no_bot",
  "no_private_storage",
  "no_supergroup",
  "no_topic_rights",
  "not_forum",
  "not_found",
  "not_linked",
  "not_added_by_owner",
  "rate_limited",
  "storage_unavailable",
  "telegram_taken",
  "telegram_unreachable",
  "token_invalid",
  "token_revoked",
  "topic_gone",
  "unauthorized",
];

function refuse(body: unknown) {
  vi.stubGlobal("fetch", async () => new Response(JSON.stringify(body), { status: 409, headers: { "content-type": "application/json" } }));
}

async function failure(): Promise<unknown> {
  try {
    await client("/api/shared/telegram").overview();
  } catch (error) {
    return error;
  }
  throw new Error("the request was not refused");
}

test("every refusal reaches the panel as its code, from the code field first, and has its own words", async () => {
  for (const code of REFUSALS) {
    refuse({ error: code });
    expect(errorCode(await failure())).toBe(code);
    refuse({ error: "A sentence for a person.", code });
    expect(errorCode(await failure())).toBe(code);
    for (const t of Object.values(words)) expect(messengerError(t.errors, code)).not.toBe(t.errors.failed);
  }
  refuse({ error: "A sentence for a person." });
  expect(errorCode(await failure())).toBe("failed");
});
