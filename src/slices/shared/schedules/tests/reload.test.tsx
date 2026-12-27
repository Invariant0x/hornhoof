import { isValidElement, type ComponentProps, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import View from "../ui/web/view";
import { parseSnapshot } from "../ui/web/client";

// There is no browser here: the state is kept between two drawings, the effects are run by hand and the buttons are pressed by hand.
const drawn = vi.hoisted(() => ({
  states: [] as unknown[],
  at: 0,
  refs: [] as { current: unknown }[],
  refAt: 0,
  effects: [] as (() => unknown)[],
  buttons: [] as { children?: unknown; onClick?: () => void }[],
  submit: undefined as ((event: unknown) => void) | undefined,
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
    CutFrame: (props: ComponentProps<typeof real.CutFrame>) => {
      for (const child of [props.children].flat() as ReactNode[])
        if (isValidElement<{ onSubmit: (event: unknown) => void }>(child) && child.type === "form") drawn.submit = child.props.onSubmit;
      return <real.CutFrame {...props} />;
    },
    Button: (props: ComponentProps<typeof real.Button>) => {
      drawn.buttons.push(props as (typeof drawn.buttons)[number]);
      return <real.Button {...props} />;
    },
  };
});

afterEach(() => {
  vi.unstubAllGlobals();
});

const PLAN = {
  id: "sched-1",
  agentId: "dev-1",
  order: "Verify deployment health",
  minutes: 15,
  enabled: true,
  workerConnected: true,
  profileChanged: false,
  nextDueAtMs: 2,
};
const snapshot = (plans: unknown[]) => ({ paused: false, workerConnected: true, plans });
const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });

function draw() {
  drawn.at = 0;
  drawn.refAt = 0;
  drawn.effects = [];
  drawn.buttons = [];
  return renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View memberId="dev-1" initialData={parseSnapshot(snapshot([PLAN]))} />
    </LocaleProvider>,
  );
}

/** A freshly opened screen; the answer is the timer's read, run by hand. */
function open() {
  drawn.states = [];
  drawn.refs = [];
  let timer = () => {};
  vi.stubGlobal("setInterval", (run: () => void) => {
    timer = run;
    return 0;
  });
  draw();
  for (const effect of drawn.effects) effect();
  return () => timer();
}

const press = (label: string) => drawn.buttons.find((b) => b.children === label)!.onClick!();
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

test("F74: a read started before a deletion does not bring the schedule back", async () => {
  let answerOld: (answer: Response) => void = () => {};
  const reads = vi
    .fn()
    .mockImplementationOnce(() => new Promise<Response>((resolve) => (answerOld = resolve)))
    .mockImplementation(async () => json(snapshot([])));
  vi.stubGlobal("fetch", async (_: string, init?: RequestInit) =>
    init?.method === "DELETE" ? new Response(null, { status: 204 }) : reads(),
  );
  const tick = open();

  tick();
  press("Remove");
  await settle();
  expect(draw()).not.toContain(PLAN.order);
  answerOld(json(snapshot([PLAN])));
  await settle();
  expect(draw()).not.toContain(PLAN.order);
});

test("F74: a refused change stays on screen through the next read by itself", async () => {
  vi.stubGlobal("fetch", async (_: string, init?: RequestInit) =>
    init?.method === "PATCH" ? json({ error: "Refused by the server" }, 409) : json(snapshot([PLAN])),
  );
  const tick = open();

  press("Disable");
  await settle();
  expect(draw()).toContain("Refused by the server");
  tick();
  await settle();
  expect(draw()).toContain("Refused by the server");
});

test("F74: the failure of a read by itself goes away with the next read that succeeds", async () => {
  let down = true;
  vi.stubGlobal("fetch", async () => (down ? json({ error: "Server is away" }, 503) : json(snapshot([PLAN]))));
  const tick = open();

  tick();
  await settle();
  expect(draw()).toContain("Server is away");
  down = false;
  tick();
  await settle();
  expect(draw()).not.toContain("Server is away");
});

test("F74: a schedule whose answer was lost and which was deleted can be made again from the same form", async () => {
  const sent: string[] = [];
  vi.stubGlobal("fetch", async (_: string, init?: RequestInit) => {
    if (init?.method === "DELETE") return new Response(null, { status: 204 });
    if (init?.method !== "POST") return json(snapshot([PLAN]));
    sent.push(JSON.parse(init.body as string).requestId);
    throw new TypeError("The answer was lost");
  });
  open();
  drawn.states[drawn.states.lastIndexOf("")] = PLAN.order;
  const submit = async () => {
    draw();
    drawn.submit!({ preventDefault: () => {} });
    await settle();
  };

  await submit();
  await submit();
  expect(sent[1]).toBe(sent[0]);
  draw();
  press("Remove");
  await settle();
  await submit();
  expect(sent[2]).not.toBe(sent[0]);
});
