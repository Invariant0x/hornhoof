import { afterEach, expect, test, vi } from "vitest";
import { mountShip } from "../../ui/web/bridge/shipViewer";
import { resolvePlan } from "../../ui/web/bridge/plan";
import { resolveJoint } from "../../ui/web/bridge/docking";
import { clampZoom, startingCamera, type Pilot, type Yard } from "../../ui/web/bridge/orbit";

const workers: Port[] = [];
const ports: MessagePort[] = [];
class Port {
  onmessage?: (m: { data: unknown }) => void;
  sent: Record<string, unknown>[] = [];
  terminate = vi.fn();
  constructor() {
    workers.push(this);
  }
  postMessage(m: Record<string, unknown>) {
    this.sent.push(m);
    if (m.kind === "viewer") ports.push(m.port as MessagePort);
  }
  send(data: unknown) {
    this.onmessage?.({ data });
  }
}
class Surface extends EventTarget {
  focus = vi.fn();
  setPointerCapture = vi.fn();
  hasPointerCapture = () => true;
  getBoundingClientRect = () => ({ left: 15, top: 10 });
  transferControlToOffscreen() {
    return {};
  }
  remove = vi.fn();
  dataset = {};
}
let cleanup: (() => void) | undefined;
function open(lessMotion = false) {
  vi.stubGlobal("Worker", Port);
  vi.stubGlobal("HTMLCanvasElement", Surface);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe = vi.fn();
      disconnect = vi.fn();
    },
  );
  vi.stubGlobal("location", new URL("https://ship.example.test"));
  vi.stubGlobal(
    "document",
    Object.assign(new EventTarget(), { hidden: false, createElement: () => new Surface() }),
  );
  vi.stubGlobal("window", Object.assign(new EventTarget(), { setTimeout, setInterval, devicePixelRatio: 1, matchMedia: () => ({ matches: lessMotion }) }));
  const pilot: Pilot = Object.assign(startingCamera(), { aliases: { "a b": "hh.alias" } });
  const events = {
    grips: vi.fn(),
    status: vi.fn(),
    progress: vi.fn(),
    free: vi.fn(),
    home: vi.fn(),
    zoom: vi.fn(),
    tap: vi.fn(),
    roster: vi.fn(),
  };
  const append = vi.fn();
  const target = {
    append,
    clientWidth: 1000,
    clientHeight: 600,
    inert: false,
  } as unknown as HTMLElement;
  const screen = mountShip(
    target,
    { root: "/scene/", version: "abc" },
    pilot,
    events,
  );
  cleanup = screen.end;
  const link = workers[0]!;
  link.send({ kind: "line", ship: "one", up: true });
  const view = workers[1]!;
  return { pilot, screen, events, link, view, target, canvas: append.mock.calls[0]![0] as HTMLCanvasElement };
}
afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  for (const port of ports.splice(0)) port.close();
  workers.length = 0;
  vi.unstubAllGlobals();
});

test("a person has priority over a cabin part and a covered deck receives no taps", () => {
  const { view, events, pilot, target } = open();
  view.send({ kind: "tap", pick: { person: "hh.alias", part: "DoorAft" } });
  expect(events.tap).toHaveBeenCalledWith("a b");
  pilot.obscured = true;
  pilot.visibilityChanged?.();
  expect(target.inert).toBe(true);
  view.send({ kind: "tap", pick: { person: "second" } });
  expect(events.tap).toHaveBeenCalledTimes(1);
  expect(view.sent.at(-1)).toEqual({ kind: "hidden", hidden: true });
  pilot.obscured = false;
  pilot.visibilityChanged?.();
  expect(target.inert).toBe(false);
  expect(workers.length).toBe(2);
});

test("the second inspection of the same room reaches the viewer and ordinary updates do nothing", () => {
  const { pilot, screen, view } = open();
  for (let i = 1; i <= 2; i++) {
    pilot.focusRoom = 10;
    screen.update();
    screen.update();
    const visits = view.sent.filter((m) => (m.order as { room?: number })?.room === 10);
    expect(visits.length).toBe(i);
    expect(pilot.focusRoom).toBeUndefined();
  }
});

test("one replacement viewer per change of ship and no input from a retired viewer", () => {
  const { link, view, events } = open();
  link.send({ kind: "line", ship: "one", up: true });
  expect(workers.length).toBe(2);
  link.send({ kind: "line", ship: "two", up: true });
  expect(workers.length).toBe(3);
  expect(view.terminate).toHaveBeenCalledOnce();
  view.send({ kind: "tap", pick: { person: "old" } });
  expect(events.tap).not.toHaveBeenCalled();
});

test("a missing drawing surface reports failure instead of waiting for an impossible first frame", () => {
  const { link, events } = open();
  vi.spyOn(Surface.prototype, "transferControlToOffscreen").mockImplementationOnce(() => {
    throw Error("lost");
  });
  link.send({ kind: "line", ship: "two", up: true });
  expect(events.status).toHaveBeenLastCalledWith("error");
  expect(workers.length).toBe(2);
  vi.restoreAllMocks();
});

test("the same 1800 percent limit applies at the first cabin and after selecting the captain", () => {
  const { pilot, screen, view, events } = open();
  pilot.zoom = clampZoom(19);
  expect(pilot.zoom).toBe(18);
  screen.update();
  pilot.selected = "captain";
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { follow: "captain", level: 18 } });
  view.send({ kind: "pinch", level: 9 });
  expect(events.zoom).toHaveBeenCalledWith(0.5);
});

test("rear is an absolute overview and the centre button restores the cabin", () => {
  const { view, pilot, screen } = open();
  expect(clampZoom(0)).toBe(0.2);
  // A trackpad moves the lens by less than a hundredth at a time: the step is kept, or the zoom never leaves 20%.
  expect(clampZoom(0.2 * 1.005)).toBe(0.2 * 1.005);
  pilot.preset = "rear";
  pilot.zoom = 0.2;
  pilot.reset++;
  screen.update();
  const rear = view.sent.at(-1)!.order;
  expect(rear).toMatchObject({ home: true, rear: true });
  expect(rear).not.toHaveProperty("turn");
  pilot.preset = "iso";
  pilot.zoom = 1;
  pilot.reset++;
  screen.update();
  expect(view.sent.at(-1)!.order).not.toHaveProperty("rear");
});

test("the lowest scale still asks for the full frame after following the captain", () => {
  const { view, pilot, screen } = open();
  pilot.selected = "captain";
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { select: "captain", follow: "captain" } });
  pilot.zoom = 0.5;
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { level: 0.5 } });
});

const pointer = (id: number, x: number, y: number, type = "touch") =>
  ({ pointerId: id, button: 0, clientX: x, clientY: y, pointerType: type } as PointerEvent);

function touch(type: string, pointerId: number, x: number, y: number, isPrimary = true) {
  return { ...pointer(pointerId, x, y), type, isPrimary } as PointerEvent;
}

function yard(): Yard {
  return {
    plan: resolvePlan(1), site: null, busy: false, open: false,
    toggle: vi.fn(), change: vi.fn(), construction: vi.fn(), connect: vi.fn(),
  };
}

test("one mounted picture receives a fitted draft, drag, invalid fit, construction and completion", () => {
  const { pilot, screen, view, canvas, events } = open();
  const start = yard();
  const current = resolveJoint(start.plan, { id: 10, parent: "0.p", entry: "10.2", station: 50, gap: 1, w: 6, d: 4.5, closed: [1] });
  const fit = vi.fn(), confirm = vi.fn();
  const selection = { current, fit, choices: [current], locked: true, confirm,
    latch: vi.fn(), rotate: vi.fn(), offset: vi.fn(), cancel: vi.fn(), togglePassage: vi.fn() };
  pilot.yard = { ...start, placement: current, selection };
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { placement: {
    room: { id: 10, w: 4.5, d: 6, turn: 1, closed: [1] },
    link: { a: 0, b: 10, outlet: "0.p", inlet: "10.2", gap: 1, normal: [0, 1] }, valid: true,
  } } });
  const sent = view.sent.length;
  screen.update();
  expect(view.sent.length).toBe(sent);
  canvas.onpointerdown!(pointer(1, 110, 100, "mouse"));
  canvas.onpointermove!(pointer(1, 200, 150, "mouse"));
  expect(view.sent.at(-1)).toEqual({ kind: "order", order: { place: [185, 140] } });
  canvas.onpointerup!(pointer(1, 210, 150, "mouse"));
  view.send({ kind: "place", point: [-33, -4] });
  expect(fit).toHaveBeenCalledWith({ point: [-33, -4] });
  view.send({ kind: "tap", pick: { person: "hh.alias" } });
  expect(events.tap).not.toHaveBeenCalled();
  expect(confirm).not.toHaveBeenCalled();
  pilot.yard = { ...pilot.yard, placement: { ...current, issue: "blocked" } };
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { placement: { valid: false } } });
  const site = { room: current.room, from: current.link.start, to: current.link.end, reduced: false };
  for (const progress of [0, 0.5]) {
    pilot.yard = { ...start, busy: true, placement: current, site: { ...site, progress } };
    screen.update();
    expect(view.sent.at(-1)).toMatchObject({ order: { placement: { valid: true, progress } } });
  }
  pilot.yard = start;
  screen.update();
  expect(view.sent.at(-1)).toEqual({ kind: "order", order: { placement: null } });
  expect(workers).toHaveLength(2);
  expect(view.terminate).not.toHaveBeenCalled();
});

test("touch preview of an item ignores stale, paused and obscured picks. A pinch zooms without placing", () => {
  const { pilot, screen, view, canvas, events } = open();
  const move = vi.fn();
  const current = { room: 10, kind: "bed" as const, id: 2, x: -44, y: 5, turn: 1 };
  const item = { name: "Bed", current, move, rotate: vi.fn(), cancel: vi.fn(), confirm: vi.fn() };
  const start = yard();
  pilot.yard = { ...start, item };
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { item: { ...current, valid: true } } });
  canvas.onpointerdown!(pointer(1, 20, 30));
  canvas.onpointerup!(pointer(1, 20, 30));
  expect(view.sent.at(-1)).toEqual({ kind: "order", order: { place: [5, 20] } });
  const sent = view.sent.length;
  canvas.onpointerdown!(pointer(2, 10, 30));
  canvas.onpointerdown!(pointer(3, 30, 30));
  canvas.onpointermove!(pointer(3, 40, 30));
  canvas.onpointerup!(pointer(3, 40, 30));
  canvas.onpointerup!(pointer(2, 10, 30));
  expect(events.zoom).not.toHaveBeenCalled();
  expect(view.sent.slice(sent)).toEqual([{ kind: "order", order: { zoom: 1.5 } }]);
  const pick = { kind: "place", point: [-45.1, 3.1] };
  view.send(pick);
  expect(move).toHaveBeenCalledWith(pick.point);
  pilot.paused = true;
  view.send(pick);
  pilot.paused = false;
  pilot.obscured = true;
  pilot.visibilityChanged?.();
  view.send(pick);
  pilot.obscured = false;
  pilot.visibilityChanged?.();
  view.send({ kind: "place", point: [NaN, 1] });
  pilot.yard = { ...start, item: { ...item, issue: "blocked" } };
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { item: { ...current, valid: false } } });
  pilot.yard = start;
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { item: null } });
  view.send(pick);
  expect(move).toHaveBeenCalledTimes(1);
});

test("only active projected walls receive a valid addressed resize, never an item or a paused deck", () => {
  const { pilot, screen, view, events } = open();
  const start = yard();
  const current = resolveJoint(start.plan, { id: 3, parent: "0.p", entry: "3.3", station: 50, gap: 0, w: 7, d: 5 });
  const fit = vi.fn();
  const selection = { current, fit, choices: [], locked: true, confirm: vi.fn(), latch: vi.fn(),
    rotate: vi.fn(), offset: vi.fn(), cancel: vi.fn(), togglePassage: vi.fn() };
  pilot.yard = { ...start, placement: current, selection };
  view.send({ kind: "ready" });
  screen.update();
  const points = [[510, 330], [425, 210], [340, 330], [425, 450]];
  view.send({kind:"grips",points});
  expect(events.grips).toHaveBeenLastCalledWith(points);
  view.send({kind:"grips",points: [[0, 0], [1, 1], [2, 2], [NaN, 3]]});
  expect(events.grips).toHaveBeenLastCalledWith([]);
  screen.grip(touch("pointerdown", 1, 100, 110), 0, [510, 330]);
  screen.grip(touch("pointermove", 1, 110, 118), 0, [510, 330]);
  expect(view.sent.at(-1)).toEqual({kind:"order",order:{place:[520,338],edge:0}});
  const resize = {kind:"place",point:[-39.25, 1.97],edge:0};
  view.send(resize);
  expect(fit).toHaveBeenCalledWith({point:resize.point,edge:0});
  view.send({...resize,edge:9});
  pilot.paused = true;
  const sent = view.sent.length;
  screen.grip(touch("pointermove", 1, 115, 125), 0, [520, 300]);
  expect(view.sent).toHaveLength(sent);
  view.send(resize);
  pilot.paused = false;
  pilot.obscured = true;
  pilot.visibilityChanged?.();
  view.send(resize);
  expect(fit).toHaveBeenCalledTimes(1);
  pilot.obscured = false;
  pilot.visibilityChanged?.();
  const move = vi.fn();
  pilot.yard = { ...start, item: { name:"Cup", current:{id:1, room:3, x:1, y:2, kind:"cup",turn:0},
    move, rotate:vi.fn(), cancel:vi.fn(), confirm:vi.fn() } };
  view.send(resize);
  expect(move).not.toHaveBeenCalled();
});

test("a replacement worker restores the selected body and its absolute sixfold zoom, unlike an explicit reset", () => {
  const { pilot, screen, view } = open();
  pilot.selected = "a b";
  pilot.zoom = 6;
  screen.update();
  view.send({ kind: "lost" });
  const replacement = workers[2]!;
  const first = replacement.sent.find(m => m.kind === "order");
  expect(first).toMatchObject({order:{select:"hh.alias",follow:"hh.alias",level:6}});
  expect(first?.order).not.toHaveProperty("zoom");
  const count = replacement.sent.length;
  screen.update();
  expect(replacement.sent).toHaveLength(count);
  pilot.reset++;
  pilot.zoom = 1;
  screen.update();
  const reset = replacement.sent.at(-1)?.order;
  expect(reset).toMatchObject({home:true});
  expect(reset).not.toHaveProperty("level");
  expect(reset).not.toHaveProperty("follow");
});

test("an unselected camera keeps its absolute level after a lost context", () => {
  const { pilot, screen, view } = open();
  pilot.zoom = 6;
  screen.update();
  view.send({kind:"lost"});
  const first = workers[2]!.sent.find(m => m.kind === "order");
  expect(first).toMatchObject({order:{level:6}});
  expect(first?.order).not.toHaveProperty("follow");
});

test.each(["grip first","canvas first","two grips"])("pinch across the preview never resizes, places or toggles (%s)", (route) => {
  const { pilot, screen, view, canvas } = open();
  const start = yard();
  const current = resolveJoint(start.plan, { id: 3, parent: "0.p", entry: "3.3", station: 50, gap: 0, w: 7, d: 5 });
  const fit = vi.fn();
  pilot.yard = { ...start, placement:current, selection:{ current, fit, choices: [], locked:true, confirm:vi.fn(),
    latch:vi.fn(),rotate:vi.fn(),offset:vi.fn(),cancel:vi.fn(),togglePassage:vi.fn() } };
  view.send({kind:"ready"});
  screen.update();
  const count = view.sent.length;
  function finger(type: "pointerdown" | "pointermove" | "pointerup" | "pointercancel", id: number, x: number) {
    const e = touch(type,id,x,50,id===1);
    const onCanvas = (route==="grip first" && id===2) || (route==="canvas first" && id===1);
    if (onCanvas) canvas[`on${type}`]!(e);
    else if (screen.grip(e,id,[50,50])) fit({toggleHatch:id});
  }
  finger("pointerdown",1,10);
  finger("pointerdown",2,50);
  finger("pointermove",2,70);
  finger(route==="two grips" ? "pointercancel" : "pointerup",2,70);
  finger("pointermove",1,15);
  finger("pointerup",1,15);
  expect(view.sent.slice(count)).toEqual([{kind:"order",order:{zoom:1.5}}]);
  expect(fit).not.toHaveBeenCalled();
  // The next single tap is independent of the completed pinch.
  screen.grip(touch("pointerdown",3,50,50),0,[30,30]);
  expect(screen.grip(touch("pointerup",3,50,50),0,[30,30])).toBe(true);
  canvas.onpointerdown!(pointer(4,120,60));
  canvas.onpointerup!(pointer(4,120,60));
  expect(view.sent.at(-1)).toEqual({kind:"order",order:{place:[105,50]}});
});

test("a restored item preview leaves the same bridge scale behind it", () => {
  const { pilot, screen, view } = open();
  pilot.zoom = 6;
  const current = { room: 10, kind: "bed", id: 2, x: -44, y: 5, turn: 1 };
  pilot.yard = { ...yard(), item: { name: "Bed", current, move: vi.fn(), rotate: vi.fn(), cancel: vi.fn(), confirm: vi.fn() } };
  screen.update();
  view.send({kind:"lost"});
  const orders = workers[2]!.sent.filter(m => m.kind === "order").map(m => m.order);
  expect(orders[0]).toMatchObject({level: 6});
  expect(orders[0]).not.toHaveProperty("item");
  expect(orders[1]).toMatchObject({item: {...current,valid:true}});
  expect(orders[1]).not.toHaveProperty("zoom");
});

test("crew locations name each fixed passage without showing infrastructure IDs", async () => {
  const { events } = open();
  const ids = [0, 29, 30, 31, 32, 33, 34, 28];
  const rows = ids.map((room, index) => ({ id: "mate-" + index, name: "Mate", room, action: "walk" }));
  ports[0]!.postMessage({ kind: "answer", value: rows });
  await vi.waitFor(() => expect(events.roster).toHaveBeenCalledOnce());
  const names = events.roster.mock.calls[0]![0].map((person: { room: string }) => person.room);
  expect(names).toEqual([
    "Central passage", "Port passage", "Starboard passage", "Forward crossing",
    "Aft crossing", "Forward crossing", "Aft crossing", "Cryocapsule hold",
  ]);
});

test("the world's rooms and actions are said in the language of the page", async () => {
  const { events } = open();
  const rooms = [{ id: 1, name: "Пилотная кабина 01" }, { id: 2, name: "Навигация" }];
  ports[0]!.postMessage({ kind: "hello", setup: { residents: [], plan: { rooms } }, slow: {} });
  ports[0]!.postMessage({ kind: "answer", value: [
    { id: "a", name: "A", room: 1, action: "Сидит" },
    { id: "b", name: "B", room: 2, action: "Садится или встаёт" },
  ] });
  await vi.waitFor(() => expect(events.roster).toHaveBeenCalledOnce());
  expect(events.roster.mock.calls[0]![0]).toMatchObject([
    { room: "Cockpit 01", action: "Sitting" },
    { room: "Navigation", action: "Sitting down or getting up" },
  ]);
});

test("a recreated picture keeps the inspected hold until a reset", () => {
  const { pilot, view, screen } = open();
  pilot.focusRoom = 28;
  screen.update();
  pilot.zoom = 2.6;
  screen.update();
  view.send({ kind: "lost" });
  const replacement = workers.at(-1)!;
  expect(replacement.sent.find(m => m.kind === "order")?.order).toMatchObject({ room: 28, level: 2.6 });
  pilot.reset++;
  screen.update();
  expect(pilot.inspectedRoom).toBeUndefined();
});

test("a first frame can take longer than the link timeout while the ship is loading", () => {
  vi.useFakeTimers();
  try {
    const { events, view } = open();
    vi.advanceTimersByTime(12_000);
    view.send({ kind: "loading", part: 0 });
    vi.advanceTimersByTime(36_000);
    expect(events.status).not.toHaveBeenCalledWith("error");
    view.send({ kind: "loading", part: 1 });
    vi.advanceTimersByTime(30_000);
    expect(events.status).not.toHaveBeenCalledWith("error");
    view.send({ kind: "ready" });
    vi.advanceTimersByTime(70_000);
    expect(events.status).toHaveBeenLastCalledWith("ready");
  } finally {
    vi.useRealTimers();
  }
});

test("a stalled layer times out and an explicit worker error is immediate", () => {
  vi.useFakeTimers();
  try {
    const { events, view } = open();
    view.send({ kind: "loading", part: 0.5 });
    vi.advanceTimersByTime(45_000);
    expect(events.status).not.toHaveBeenCalledWith("error");
    view.send({ kind: "loading", part: 0.5 });
    vi.advanceTimersByTime(15_000);
    expect(events.status).toHaveBeenLastCalledWith("error");
    events.status.mockClear();
    view.send({ kind: "error" });
    expect(events.status).toHaveBeenCalledWith("error");
  } finally {
    vi.useRealTimers();
  }
});

test("the world's canvas is seen only once there is a sky on it, or the ship from a world that sends no sky", () => {
  const { view, events, canvas } = open();
  expect(canvas.dataset).not.toHaveProperty("shown");
  view.send({ kind: "loading", part: 0.4 });
  expect(canvas.dataset).not.toHaveProperty("shown");
  expect(events.progress).toHaveBeenLastCalledWith(0.4);
  view.send({ kind: "sky" });
  expect(canvas.dataset).toHaveProperty("shown");
  expect(events.status).not.toHaveBeenCalledWith("ready");
  view.send({ kind: "lost" });
  const again = workers[2]!;
  again.send({ kind: "ready" });
  expect(events.progress).toHaveBeenLastCalledWith(1);
  expect(events.status).toHaveBeenLastCalledWith("ready");
});

test("less motion and a lost view opened again ask for no approach and no fade", () => {
  const calm = (view: Port) => (view.sent[0]!.options as { calm: boolean }).calm;
  const first = open();
  expect(calm(first.view)).toBe(false);
  expect(first.canvas.dataset).not.toHaveProperty("calm");
  first.view.send({ kind: "lost" });
  expect(calm(workers[2]!)).toBe(true);
  cleanup!();
  workers.length = 0;
  expect(calm(open(true).view)).toBe(true);
});

test("the view learns how many fingers the screen takes: Safari names a Mac and a phone alike", () => {
  vi.stubGlobal("navigator", { maxTouchPoints: 5 });
  expect(open().view.sent[0]!.options).toMatchObject({ touches: 5 });
});

test("a changed alias map reaches the running view: the new member's body is followed, tapped and named", () => {
  const { pilot, screen, view, events } = open();
  pilot.selected = "new mate";
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { select: "new mate" } });
  pilot.aliases = { ...pilot.aliases, "new mate": "hh.new" };
  screen.update();
  expect(view.sent.at(-1)).toMatchObject({ order: { select: "hh.new", follow: "hh.new" } });
  view.send({ kind: "tap", pick: { person: "hh.new" } });
  expect(events.tap).toHaveBeenLastCalledWith("new mate");
  expect(workers).toHaveLength(2);
});

test("a line lost after the ship was seen empties the bar until it is back", () => {
  const { link, view, events } = open();
  view.send({ kind: "ready" });
  link.send({ kind: "line", up: false });
  expect(events.progress).toHaveBeenLastCalledWith(0);
  expect(events.status).toHaveBeenLastCalledWith("loading");
  link.send({ kind: "line", ship: "one", up: true });
  expect(events.progress).toHaveBeenLastCalledWith(1);
  expect(events.status).toHaveBeenLastCalledWith("ready");
});
