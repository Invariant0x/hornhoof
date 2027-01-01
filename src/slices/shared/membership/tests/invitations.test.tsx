import type { ComponentProps, FormEvent } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Session } from "@contract";
import { Invitations } from "../ui/web/invitations";

// There is no browser here: the state is kept between two drawings, the effects are run by hand and the buttons are pressed by hand.
const drawn = vi.hoisted(() => ({
  states: [] as unknown[],
  at: 0,
  refs: [] as { current: unknown }[],
  refAt: 0,
  effects: [] as (() => unknown)[],
  buttons: [] as { children?: unknown; onClick?: () => void }[],
  submit: undefined as unknown as (event: unknown) => void,
}));
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (first: unknown) => {
    const at = drawn.at++;
    if (!(at in drawn.states)) drawn.states[at] = first;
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
    Button: (props: ComponentProps<typeof real.Button>) => {
      drawn.buttons.push(props as (typeof drawn.buttons)[number]);
      return <real.Button {...props} />;
    },
    ConfirmInline: (props: ComponentProps<typeof real.ConfirmInline>) => {
      drawn.buttons.push({ children: props.confirm, onClick: props.onConfirm });
      return props.children(() => {});
    },
    FieldRow: (props: { onSubmit: (event: FormEvent) => void }) => {
      drawn.submit = props.onSubmit as (event: unknown) => void;
      return null;
    },
  };
});

const user = { id: "captain", name: "Mira", email: "captain@example.test", owner: true };
const session: Session = { setup: false, external: false, user, members: [user], mailReady: false, instance: "ship" };
const old = { id: "old", email: "old@example.test", expiresAt: 4_000_000_000 };
const fresh = { id: "fresh", email: "new@example.test", expiresAt: 4_000_000_000 };
let typed = fresh.email;
const token = "K".repeat(43);

function draw() {
  drawn.at = 0;
  drawn.refAt = 0;
  drawn.effects = [];
  drawn.buttons = [];
  return renderToStaticMarkup(<Invitations session={session} />);
}
const settle = () => vi.advanceTimersByTimeAsync(0);
const press = (label: string) => drawn.buttons.find((b) => b.children === label)!.onClick!();

/** A screen with one waiting link whose next read of the list is held until `late` is called. */
async function polled() {
  let answer: (response: Response) => void = () => {};
  const reads = vi
    .fn<() => Promise<Response>>()
    .mockResolvedValueOnce(Response.json([old]))
    .mockImplementationOnce(() => new Promise((resolve) => (answer = resolve)));
  vi.stubGlobal("fetch", async (path: string, init?: RequestInit) => {
    if (init?.method !== "POST") return reads();
    return path.endsWith("/revoke")
      ? new Response(null, { status: 204 })
      : Response.json({ invitation: fresh, token }, { status: 201 });
  });
  draw();
  drawn.effects[0]!();
  await settle();
  draw();
  drawn.effects[1]!();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(reads).toHaveBeenCalledTimes(2);
  return async (list: unknown[]) => {
    answer(Response.json(list));
    await settle();
  };
}

beforeEach(() => {
  typed = fresh.email;
  drawn.states = [];
  drawn.refs = [];
  vi.useFakeTimers();
  vi.stubGlobal("window", Object.assign(globalThis, { location: { origin: "http://localhost" } }));
  vi.stubGlobal("document", { hidden: false, addEventListener() {}, removeEventListener() {} });
  vi.stubGlobal("FormData", class { get = () => typed; });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a read sent before a link was created does not take the issued link off the screen", async () => {
  const late = await polled();
  drawn.submit({ preventDefault() {}, currentTarget: { reset() {} } });
  await settle();
  expect(draw()).toContain("#invite=" + token);
  await late([old]);
  expect(draw()).toContain("#invite=" + token);
});

test("a read sent before a revocation does not bring the revoked link back", async () => {
  const late = await polled();
  draw();
  press("Confirm revocation");
  await settle();
  expect(draw()).not.toContain(old.email);
  await late([old]);
  expect(draw()).not.toContain(old.email);
});

test("a refused link brings the one that stands in the way into the list, to be revoked", async () => {
  const lists = [[], [old]];
  vi.stubGlobal("fetch", async (_: string, init?: RequestInit) =>
    init?.method === "POST" ? Response.json({ error: "issued" }, { status: 409 }) : Response.json(lists.shift()),
  );
  draw();
  drawn.effects[0]!();
  await settle();
  expect(draw()).not.toContain(old.email);
  drawn.submit({ preventDefault() {}, currentTarget: { reset() {} } });
  await settle();
  expect(draw()).toContain(old.email);
});

test("an owner who types their own address reads that it is taken, not that only an owner invites", async () => {
  vi.stubGlobal("fetch", async (_: string, init?: RequestInit) =>
    init?.method === "POST" ? Response.json({ error: "Only the owner can do this." }, { status: 403 }) : Response.json([]),
  );
  draw();
  drawn.effects[0]!();
  await settle();
  draw();
  typed = "Captain@example.test";
  drawn.submit({ preventDefault() {}, currentTarget: { reset() {} } });
  await settle();
  const html = draw();
  expect(html).toContain("This address is already in use.");
  expect(html).not.toContain("Only the owner");
});

test("a browser whose clock runs ahead of the server keeps the link just created on the screen", async () => {
  const issued = { ...fresh, expiresAt: Date.now() / 1000 - 60 };
  const lists = [[], [issued]];
  vi.stubGlobal("fetch", async (_: string, init?: RequestInit) =>
    init?.method === "POST" ? Response.json({ invitation: issued, token }, { status: 201 }) : Response.json(lists.shift()),
  );
  draw();
  drawn.effects[0]!();
  await settle();
  draw();
  drawn.submit({ preventDefault() {}, currentTarget: { reset() {} } });
  await settle();
  draw();
  for (const effect of drawn.effects.slice(1)) effect();
  await vi.advanceTimersByTimeAsync(1_000);
  expect(draw()).toContain("#invite=" + token);
});
