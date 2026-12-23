// The server as a card's client meets it in the providers tests: each method answers from its own queue (the last
// answer repeats), every request is noted; nothing goes past 127.0.0.1, nothing is paid. Only the plain handler is
// here: each test file puts it in place of fetch itself.

export type Reply = { status: number; body: unknown } | Promise<{ status: number; body: unknown }>;
export type Asked = { line: string; method: string; url: string; body?: unknown; signal?: AbortSignal };

/** The handler that answers in place of fetch, and the requests it was asked, in order. */
export function fakeServer(replies: Partial<Record<"GET" | "PUT" | "DELETE", Reply[]>>) {
  const asked: Asked[] = [];
  const answer = async (url: string, init?: RequestInit): Promise<Response> => {
    const method = init?.method ?? "GET";
    asked.push({
      line: method + " " + url,
      method,
      url,
      ...(typeof init?.body === "string" ? { body: JSON.parse(init.body) } : {}),
      ...(init?.signal ? { signal: init.signal } : {}),
    });
    const queue = replies[method === "PUT" || method === "DELETE" ? method : "GET"] ?? [];
    const next = await (queue.length > 1 ? queue.shift() : queue[0]);
    if (!next) throw new TypeError("offline");
    return new Response(JSON.stringify(next.body), { status: next.status });
  };
  return { asked, answer };
}

/** "METHOD url" of every request, in order. */
export const lines = (asked: readonly Asked[]) => asked.map((one) => one.line);

/** An answer held back until the test opens it: a request that is still running. */
export function later() {
  let open: (reply: { status: number; body: unknown }) => void = () => {};
  const reply = new Promise<{ status: number; body: unknown }>((resolve) => {
    open = resolve;
  });
  return { reply, open };
}
