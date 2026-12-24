import { afterEach, expect, it, vi } from "vitest";
import { learn } from "./said";
import { allowStorageWrites, api, apiWrite, ApiError, errorText } from "./api";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const answers = (...statuses: number[]) => {
  const calls: string[] = [];
  vi.stubGlobal("fetch", async (url: string) => {
    calls.push(url);
    const status = statuses.shift() ?? 200;
    return new Response(JSON.stringify(status === 200 ? { ok: true } : { error: "full" }), { status });
  });
  return calls;
};

const COMMAND_ID_RE = /^[A-Za-z0-9](?:[A-Za-z0-9._-]*[A-Za-z0-9])?$/;
const isValidCommandId = (value: string | null): value is string =>
  value !== null && value.length >= 1 && value.length <= 64 && !value.includes("..") && COMMAND_ID_RE.test(value);

const captureRequests = (...statuses: number[]) => {
  const seen: { url: string; method: string; key: string | null; body: unknown }[] = [];
  vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
    const headers = new Headers(init?.headers);
    seen.push({
      url,
      method: (init?.method ?? "GET").toUpperCase(),
      key: headers.get("Idempotency-Key"),
      body: init?.body,
    });
    const status = statuses.shift() ?? 200;
    return new Response(JSON.stringify(status === 200 ? { ok: true } : { error: "full" }), { status });
  });
  return seen;
};

it("retries a full-disk write only at the addresses the host allowed", async () => {
  vi.useFakeTimers();
  allowStorageWrites(/^\/api\/things\/[\w-]+\/state$/);
  const calls = answers(507, 200);
  const done = apiWrite("/api/things/a/state", { method: "PUT", body: "{}" });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await done).toEqual({ ok: true });
  expect(calls).toHaveLength(2);
});

it("fails at once at an address the host did not allow, and when nothing is allowed", async () => {
  allowStorageWrites(/^\/api\/things\/[\w-]+\/state$/);
  const calls = answers(507);
  await expect(apiWrite("/api/other/state", { method: "PUT", body: "{}" })).rejects.toBeInstanceOf(ApiError);
  expect(calls).toHaveLength(1);
  allowStorageWrites(/^$/);
});

it("retries JSON POST/PUT writes for departments and project-tools on 507, never GET or bodyless DELETE", async () => {
  vi.useFakeTimers();
  allowStorageWrites(
    /^\/api\/(shared\/departments(?:\/[^?#]+)?|shared\/project-tools(?:\/[^?#]+)?)$/,
  );

  const postCalls = answers(507, 200);
  const postDone = apiWrite("/api/shared/departments", { method: "POST", body: JSON.stringify({ expectedRevision: 0 }) });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await postDone).toEqual({ ok: true });
  expect(postCalls).toHaveLength(2);

  const putCalls = answers(507, 200);
  const putDone = apiWrite("/api/shared/departments/d1", { method: "PUT", body: JSON.stringify({ expectedRevision: 1 }) });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await putDone).toEqual({ ok: true });
  expect(putCalls).toHaveLength(2);

  const toolCalls = answers(507, 200);
  const toolDone = apiWrite("/api/shared/project-tools/t1/disable", { method: "POST", body: JSON.stringify({ expectedRevision: 2 }) });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await toolDone).toEqual({ ok: true });
  expect(toolCalls).toHaveLength(2);

  const getCalls = answers(507);
  await expect(apiWrite("/api/shared/departments", { method: "GET" })).rejects.toBeInstanceOf(ApiError);
  expect(getCalls).toHaveLength(1);

  const delCalls = answers(507);
  await expect(apiWrite("/api/shared/departments/d1?expectedRevision=1", { method: "DELETE" })).rejects.toBeInstanceOf(ApiError);
  expect(delCalls).toHaveLength(1);

  allowStorageWrites(/^$/);
});

it("attaches a valid Idempotency-Key to PUT /state and POST /api/project and keeps it across 507 retries", async () => {
  vi.useFakeTimers();
  allowStorageWrites(/^\/api\/(project|things\/[\w-]+\/state(?:\?.*)?)$/);

  const putSeen = captureRequests(507, 507, 200);
  const putBody = JSON.stringify({ revision: 1, value: { ok: true } });
  const putDone = apiWrite("/api/things/a/state?v=1", { method: "PUT", body: putBody });
  await vi.advanceTimersByTimeAsync(1000);
  await vi.advanceTimersByTimeAsync(2000);
  expect(await putDone).toEqual({ ok: true });
  expect(putSeen).toHaveLength(3);
  const putKey = putSeen[0]?.key ?? null;
  expect(isValidCommandId(putKey)).toBe(true);
  for (const call of putSeen) {
    expect(call.key).toBe(putKey);
    expect(call.body).toBe(putBody);
  }

  const postSeen = captureRequests(507, 507, 200);
  const postBody = JSON.stringify({ "shared/a": { revision: 0, value: { x: 1 } } });
  const postDone = apiWrite("/api/project", { method: "POST", body: postBody });
  await vi.advanceTimersByTimeAsync(1000);
  await vi.advanceTimersByTimeAsync(2000);
  expect(await postDone).toEqual({ ok: true });
  expect(postSeen).toHaveLength(3);
  const postKey = postSeen[0]?.key ?? null;
  expect(isValidCommandId(postKey)).toBe(true);
  expect(postKey).not.toBe(putKey);
  for (const call of postSeen) {
    expect(call.key).toBe(postKey);
    expect(call.body).toBe(postBody);
  }

  allowStorageWrites(/^$/);
});

it("generates distinct keys per write without mutating init or caller headers, and preserves explicit keys", async () => {
  vi.useFakeTimers();
  allowStorageWrites(/^\/api\/things\/[\w-]+\/state$/);

  const originalHeaders = { "X-Custom": "1" };
  const init: RequestInit = { method: "PUT", body: "{}", headers: originalHeaders };
  const seen = captureRequests(200, 200);
  await apiWrite("/api/things/a/state", init);
  await apiWrite("/api/things/a/state", init);
  expect(seen).toHaveLength(2);
  expect(isValidCommandId(seen[0]?.key ?? null)).toBe(true);
  expect(isValidCommandId(seen[1]?.key ?? null)).toBe(true);
  expect(seen[0]?.key).not.toBe(seen[1]?.key);
  expect(Object.keys(originalHeaders)).toEqual(["X-Custom"]);
  expect(init.headers).toBe(originalHeaders);

  const explicitSeen = captureRequests(507, 200);
  const callerHeaders = new Headers({ "idempotency-key": "caller-custom-key-42" });
  const done = apiWrite("/api/things/a/state", {
    method: "PUT",
    body: JSON.stringify({ revision: 2, value: {} }),
    headers: callerHeaders,
  });
  await vi.advanceTimersByTimeAsync(1000);
  expect(await done).toEqual({ ok: true });
  expect(explicitSeen).toHaveLength(2);
  expect(explicitSeen[0]?.key).toBe("caller-custom-key-42");
  expect(explicitSeen[1]?.key).toBe("caller-custom-key-42");
  expect(callerHeaders.get("idempotency-key")).toBe("caller-custom-key-42");

  allowStorageWrites(/^$/);
});

it("does not add Idempotency-Key to non-document requests", async () => {
  const seen = captureRequests(200, 200, 200, 200);
  await apiWrite("/api/shared/departments", { method: "POST", body: "{}" });
  await apiWrite("/api/shared/departments/d1", { method: "PUT", body: "{}" });
  await apiWrite("/api/project", { method: "GET" });
  await apiWrite("/api/things/a/state", { method: "DELETE" });
  expect(seen).toHaveLength(4);
  for (const call of seen) {
    expect(call.key).toBeNull();
  }
});

it("falls back to valid unique CommandIds when crypto.randomUUID is unavailable", async () => {
  const seen = captureRequests(200, 200);
  vi.stubGlobal("crypto", {
    getRandomValues(arr: Uint8Array) {
      for (let i = 0; i < arr.length; i++) arr[i] = (i + seen.length * 17) & 0xff;
      return arr;
    },
  });
  await apiWrite("/api/things/a/state", { method: "PUT", body: "{}" });
  await apiWrite("/api/things/a/state", { method: "PUT", body: "{}" });
  expect(isValidCommandId(seen[0]?.key ?? null)).toBe(true);
  expect(isValidCommandId(seen[1]?.key ?? null)).toBe(true);
  expect(seen[0]?.key).not.toBe(seen[1]?.key);

  vi.stubGlobal("crypto", undefined);
  const fallbackSeen = captureRequests(200, 200);
  await apiWrite("/api/things/a/state", { method: "PUT", body: "{}" });
  await apiWrite("/api/things/a/state", { method: "PUT", body: "{}" });
  expect(isValidCommandId(fallbackSeen[0]?.key ?? null)).toBe(true);
  expect(isValidCommandId(fallbackSeen[1]?.key ?? null)).toBe(true);
  expect(fallbackSeen[0]?.key).not.toBe(fallbackSeen[1]?.key);
});

it("§29: a refusal carries the server's machine code next to its text; an old refusal without a code still works", async () => {
  const reply = (body: unknown, status: number) =>
    vi.stubGlobal("fetch", async () => new Response(JSON.stringify(body), { status }));
  reply({ error: "Данные обновлены другим участником.", code: "revision_conflict" }, 409);
  const coded = await api("/api/x").catch((e: unknown) => e);
  expect(coded).toBeInstanceOf(ApiError);
  expect(coded).toMatchObject({ status: 409, code: "revision_conflict", message: "Данные обновлены другим участником." });
  reply({ error: "old text" }, 422);
  const old = await api("/api/x").catch((e: unknown) => e);
  expect(old).toMatchObject({ status: 422, message: "old text" });
  expect((old as ApiError).code).toBeUndefined();
  reply({ error: "x", code: 7 }, 400);
  expect(((await api("/api/x").catch((e: unknown) => e)) as ApiError).code).toBeUndefined();
});

it("keeps only a valid list of file names on a refusal and never serializes the response body", async () => {
  const names = ["README.md", "docs/Черновик 01.md"];
  const refusal = async (files?: unknown) => {
    vi.stubGlobal("fetch", async () =>
      Response.json({ error: "Conflict", code: "conflict", files, privateDetail: "internal detail" }, { status: 409 }));
    return apiWrite("/api/example/file", { method: "DELETE" }).catch((error: unknown) => error);
  };
  const refused = await refusal(names);
  expect(refused).toBeInstanceOf(ApiError);
  expect(refused).toMatchObject({ code: "conflict", status: 409, files: names });
  expect(refused).not.toHaveProperty("privateDetail");
  expect(refused).not.toHaveProperty("body");
  expect(JSON.stringify(refused)).not.toContain("README.md");
  for (const bad of [undefined, null, 7, "name", ["name", { detail: "private" }]]) {
    expect(await refusal(bad)).not.toHaveProperty("files");
  }
});

it("retains a machine-readable refusal reason separately from the main code without logging it", async () => {
  const refusal = async (reason?: unknown) => {
    vi.stubGlobal("fetch", async () =>
      Response.json({ code: "conflict", error: "Conflict", reason, files: ["a.txt"] }, { status: 409 }));
    return apiWrite("/api/example", { method: "POST", body: "{}" }).catch((error: unknown) => error);
  };
  const error = await refusal("version_changed");
  expect(error).toBeInstanceOf(ApiError);
  expect(error).toMatchObject({ code: "conflict", reason: "version_changed", files: ["a.txt"] });
  expect(JSON.stringify(error)).not.toContain("version_changed");
  for (const bad of [undefined, null, "", "raw text", "../data", "a".repeat(65), 42, ["locked"], { code: "busy" }]) {
    expect(await refusal(bad)).not.toHaveProperty("reason");
  }
});

it("§29: errorText shows the dictionary text of a known code, else the server's text, else the fallback", () => {
  const words = { revision_conflict: "Someone else changed this. Check the changes." };
  expect(errorText(new ApiError(409, "Данные обновлены", "revision_conflict"), words, "fb")).toBe(words.revision_conflict);
  expect(errorText(new ApiError(409, "server text", "unknown_code"), words, "fb")).toBe("server text");
  expect(errorText(new ApiError(500, ""), words, "fb")).toBe("fb");
  expect(errorText(new Error("plain"), words, "fb")).toBe("plain");
  expect(errorText("nothing", words, "fb")).toBe("fb");
  expect(errorText(new ApiError(409, "t", "toString"), words, "fb")).toBe("t");
});

it("a refusal with no words from the server is said in the language of the interface", async () => {
  try {
    for (const [lang, refused, silent] of [
      ["en", "The request was refused. Check your access.", "No answer from the app."],
      ["ru", "Запрос отклонён. Проверьте доступ.", "Нет ответа от приложения."],
      ["pt-BR", "O pedido foi recusado. Verifique o acesso.", "O aplicativo não respondeu."],
    ]) {
      vi.stubGlobal("document", { documentElement: { lang } });
      vi.stubGlobal("fetch", async () => new Response(null, { status: 405 }));
      await expect(api("/api/project")).rejects.toThrow(refused);
      vi.stubGlobal("fetch", async () => new Response("", { status: 200 }));
      await expect(api("/api/project")).rejects.toThrow(silent);
    }
  } finally {
    vi.unstubAllGlobals();
  }
});

learn({ "Repository not found": { ru: "Репозиторий не найден", "pt-BR": "Repositório não encontrado" } });

it("shows the server's English refusal in the page's language, its reason kept", async () => {
  const said = async (error: string) => {
    vi.stubGlobal("fetch", async () => new Response(JSON.stringify({ error, code: "invalid" }), { status: 409 }));
    return ((await api("/api/x").catch((refusal: unknown) => refusal)) as ApiError).message;
  };
  vi.stubGlobal("document", { documentElement: { lang: "ru" } });
  expect(await said("Repository not found")).toBe("Репозиторий не найден");
  expect(await said("A refusal no dictionary knows")).toBe("A refusal no dictionary knows");
  vi.stubGlobal("document", { documentElement: { lang: "en" } });
  expect(await said("Repository not found")).toBe("Repository not found");
});

it("takes a proxy's own page for a lost line, and the server's refusal with the same status for a refusal", async () => {
  const met = async (answer: Response) => {
    vi.stubGlobal("fetch", async () => answer);
    return api("/api/x").catch((error: unknown) => error);
  };
  for (const status of [502, 503, 504, 522, 530]) {
    expect(await met(new Response("<html>Bad gateway</html>", { status }))).toBeInstanceOf(TypeError);
    expect(await met(Response.json({ error: "no model" }, { status }))).toMatchObject({ name: "ApiError", status });
  }
  vi.unstubAllGlobals();
});

it("says a rejected fetch in the page's language, its cause kept, and passes an abort as it is", async () => {
  const met = async (rejection: Error) => {
    vi.stubGlobal("fetch", async () => Promise.reject(rejection));
    return api("/api/x").catch((error: unknown) => error);
  };
  vi.stubGlobal("document", { documentElement: { lang: "ru" } });
  const down = new TypeError("Failed to fetch");
  const said = (await met(down)) as TypeError;
  expect(said).toBeInstanceOf(TypeError);
  expect(said.message).toBe("Нет ответа от приложения.");
  expect(said.cause).toBe(down);
  for (const name of ["AbortError", "TimeoutError"]) {
    const stopped = new DOMException("stopped", name);
    expect(await met(stopped)).toBe(stopped);
  }
});
