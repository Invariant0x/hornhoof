import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { Access } from "./Access";

// There is no browser here: the state is kept between two drawings, the effect is run by hand and "Try again" is pressed by hand.
const drawn = vi.hoisted(() => ({
  states: [] as unknown[],
  at: 0,
  refs: [] as { current: unknown }[],
  refAt: 0,
  effects: [] as (() => unknown)[],
  retry: undefined as (() => void) | undefined,
}));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (first: unknown) => {
    const at = drawn.at++;
    if (!(at in drawn.states)) drawn.states[at] = typeof first === "function" ? first() : first;
    const set = (next: unknown) => {
      drawn.states[at] = typeof next === "function" ? next(drawn.states[at]) : next;
    };
    return [drawn.states[at], set];
  },
  useRef: (first: unknown) => (drawn.refs[drawn.refAt++] ??= { current: first }),
  useEffect: (effect: () => unknown) => void drawn.effects.push(effect),
}));
vi.mock("#controls", async (original) => {
  const real = await original<typeof import("#controls")>();
  return {
    ...real,
    Loading: (props: Parameters<typeof real.Loading>[0]) => {
      drawn.retry = props.onRetry;
      return <p>{props.error}</p>;
    },
  };
});
vi.mock("./shell", () => ({ useWorldPresent: () => false }));
vi.mock("./world", () => ({ useOnboardingHulls: () => ({}) }));
vi.mock("./lazyWorld", () => ({}));

const token = "K".repeat(43);

function draw() {
  drawn.at = 0;
  drawn.refAt = 0;
  drawn.effects = [];
  return renderToStaticMarkup(<Access>{() => null}</Access>);
}
async function run() {
  draw();
  drawn.effects[0]!();
  await vi.advanceTimersByTimeAsync(0);
  return draw();
}

/** Opens a sign-in link against a server that answers each request with the next of `answers`. */
async function opened(...answers: (() => Response)[]) {
  return openedAt("#login=" + token, ...answers);
}
async function openedAt(hash: string, ...answers: (() => Response)[]) {
  drawn.states = [];
  drawn.refs = [];
  const sent: string[] = [];
  vi.stubGlobal("fetch", async (path: string, init?: RequestInit) => {
    sent.push(path.split("/").at(-1)! + (typeof init?.body === "string" ? init.body : ""));
    return answers.shift()!();
  });
  vi.stubGlobal("location", { hash, protocol: "https:", pathname: "/", search: "", reload: () => sent.push("reload") });
  return { shown: await run(), sent };
}
const again = () => {
  drawn.retry!();
  return run();
};
const down = () => {
  throw new TypeError("Failed to fetch");
};
const refusal = (status: number) => () => Response.json({ error: "refused" }, { status });
const redeem = "redeem" + JSON.stringify({ token });
const user = { id: "captain", name: "Mira", email: "captain@example.test", owner: true };

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a sign-in link is called bad only when the server says so, and an unanswered one is sent again", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("history", { state: null, replaceState() {} });

  for (const unanswered of [down, refusal(503), refusal(429)]) {
    const { shown, sent } = await opened(unanswered, refusal(403));
    expect(shown).toContain("Couldn’t reach the project.");
    expect(await again()).toContain("This sign-in link is invalid or has expired.");
    expect(sent).toEqual([redeem, redeem]);
  }

  // The link was taken and the project did not load: the link is not sent twice.
  const { shown, sent } = await opened(() => Response.json({ user, members: [user] }), down, down);
  expect(shown).toContain("Couldn’t reach the project.");
  await again();
  expect(sent).toEqual([redeem, "project", "membership"]);
});

test("a used link opens the project of someone signed in, and a taken address is named", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("history", { state: null, replaceState() {} });
  const conflict = (error: string, code?: string) => () => Response.json({ error, code }, { status: 409 });

  const signedIn = await opened(
    conflict("Sign out of the current profile first.", "signed_in"),
    () => Response.json({ user, members: [user] }),
    down,
  );
  expect(signedIn.sent).toEqual([redeem, "membership", "project"]);

  const taken = await opened(conflict("This address is already in use."));
  expect(taken.shown).toContain("This address is already in use.");
  expect(taken.sent).toEqual([redeem]);
});

test("a dead link to a new address is called dead to someone signed in, and the next try opens the project", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("history", { state: null, replaceState() {} });
  const { shown, sent } = await openedAt(
    "#email=" + token,
    () => Response.json({ error: "Sign out of the current profile first.", code: "signed_in" }, { status: 409 }),
    () => Response.json({ user, members: [user] }),
    down,
  );
  expect(shown).toContain("This sign-in link is invalid or has expired.");
  await again();
  expect(sent).toEqual([redeem, "membership", "project"]);
});

test("a link pasted into the open page starts the page anew, and another fragment does not", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("history", { state: null, replaceState() {} });
  let change = () => {};
  vi.stubGlobal("addEventListener", (_: string, listener: () => void) => (change = listener));
  const { sent } = await openedAt("", down);
  drawn.effects[1]!();
  location.hash = "#canon";
  change();
  expect(sent).toEqual(["membership"]);
  location.hash = "#invite=" + token;
  change();
  expect(sent).toEqual(["membership", "reload"]);
});
