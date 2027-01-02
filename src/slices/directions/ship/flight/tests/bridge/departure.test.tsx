import { renderToStaticMarkup } from "react-dom/server";
import * as T from "three";
import { expect, test, vi } from "vitest";
import { deckCast, nameScene } from "../../ui/web/bridge/Bridge";
import bridgeSource from "../../ui/web/bridge/Bridge.tsx?raw";
import { Clock } from "../../ui/web/bridge/Console";
import { ShipMenu } from "../../ui/web/bridge/HullPicker";
import { frameLoop } from "../../ui/web/bridge/frameLoop";
import { tr } from "../../ui/web/bridge/labels";
import { lens, startingCamera, stepSimulationClock } from "../../ui/web/bridge/orbit";
import { enginePower } from "../../ui/web/bridge/pilot/cabin";
import { createOrbitCosmos } from "../../ui/web/bridge/cosmos/orbitSync";

test("the letter menu keeps the ship and account and offers the vault to the owner alone", () => {
  for (const owner of [true, false]) {
    const account = { name: "Alma", owner, logout: vi.fn() };
    const html = renderToStaticMarkup(<ShipMenu name="Keel" account={account} navigate={vi.fn()} />);
    expect(html).toContain("Keel");
    expect(html).toContain("Alma");
    expect([...html.matchAll(/<button[^>]*>.*?<\/svg>(.*?)<\/button>/gs)].map(m => m[1]))
      .toEqual([...(owner ? [tr("Хранилище")] : []), tr("Настройки"), tr("О программе"), tr("Выйти")]);
  }
});

test("only active agents get a deck profile and their provider mark is preserved", () => {
  const agent = { name: "A", online: true, role: "tech", subscription: "test", providerMark: "/local/logo.svg" };
  const contacts = { captain: agent, visitor: { ...agent, kind: "human" as const }, a: agent };
  expect(deckCast({}, new Set())).toEqual({});
  expect(deckCast(contacts, new Set())).toEqual({});
  expect(deckCast(contacts, new Set(Object.keys(contacts)))).toEqual({
    a: { name: "A", providerMark: agent.providerMark },
  });
});

test("waiting keeps the flight at zero and the independent crew clock running", () => {
  const state = { ...startingCamera(true), flightStarted: false, flightSeconds: 80 };
  expect([state.preset, state.zoom]).toEqual(["rear", lens.minimum]);
  const html = renderToStaticMarkup(<Clock state={state} paused={false} useElapsedSeconds={() => 80} toggle={vi.fn()} />);
  expect(html).toContain("00:00:00");
  expect(html).toContain("0" + tr(" км"));
  const crew = { time: 3, skySeconds: 0, prev: 1000, wasPaused: false };
  stepSimulationClock(crew, 1200, false, state.flightStarted && state.motion);
  expect(crew.time).toBeCloseTo(3.2);
  expect(crew.skySeconds).toBe(0);

  const el = { dataset: {} } as HTMLElement;
  const drawSpace = vi.fn(() => ({ nebulaIntensity: 0, nebulaColor: "#000000", nebulaPhase: "none" as const }));
  const cosmos = createOrbitCosmos({ scene: new T.Scene(), el, drawSpace });
  const camera = new T.Quaternion();
  for (const time of [3, 400]) {
    cosmos.drawAndSync(state, camera, 1, time, 1, 1, time);
    expect(drawSpace).toHaveBeenLastCalledWith(camera, 1, 0, 1, 1, 0, false);
    expect(el.dataset.flightKm).toBe("0");
  }
  state.flightStarted = true;
  state.flightSeconds = 2;
  expect(cosmos.checkDirty(state, false)).toBe(true);
  cosmos.drawAndSync(state, camera, 1, .1, 1, 1, 400.1);
  expect(el.dataset.flightKm).toBe("206");
});

test("both ion channels go dark and restore their exact settings without switching off work lights", () => {
  const root = new T.Group();
  const materials = ["plasma", "podIon", "amber"].map(name => {
    const material = new T.MeshStandardMaterial({ color: 0x99aaff, emissiveIntensity: 3 });
    material.name = name;
    root.add(new T.Mesh(new T.BoxGeometry(), material));
    return material;
  });
  const power = enginePower(root);
  power(0);
  power(0);
  expect(materials.map(m => m.emissiveIntensity)).toEqual([0, 0, 3]);
  power(.5);
  expect(materials.map(m => m.emissiveIntensity)).toEqual([1.5, 1.5, 3]);
  power(1);
  expect(materials.map(m => m.emissiveIntensity)).toEqual([3, 3, 3]);
  expect(materials.every(m => m.color.getHex() === 0x99aaff)).toBe(true);
});

test("hidden and covered decks stop scheduling, and resume once with a fresh time anchor", () => {
  const queue = new Map<number, FrameRequestCallback>();
  const draw = vi.fn(), resume = vi.fn();
  let id = 0;
  const visible = frameLoop(draw, resume, cb => {
    queue.set(++id, cb);
    return id;
  }, n => queue.delete(n));
  visible(false);
  expect(queue.size).toBe(0);
  visible(true);
  visible(true);
  const frame = queue.get(id)!;
  queue.delete(id);
  frame(10);
  expect(draw).toHaveBeenCalledOnce();
  expect(queue.size).toBe(1);
  visible(false);
  visible(false);
  expect(queue.size).toBe(0);
  visible(true);
  expect(queue.size).toBe(1);
  expect(resume).toHaveBeenCalledTimes(2);
});

test("a flight counted anew, or wrecked, gets a clock whose distance starts from its own count", () => {
  expect(bridgeSource).toContain("<Clock key={`${fromMs}:${!!wreck}`} ");
});

test("the scene is named in the language of the page, again after another is chosen", () => {
  const setAttribute = vi.fn();
  nameScene({ querySelector: () => ({ setAttribute }) } as unknown as ParentNode);
  expect(setAttribute).toHaveBeenCalledWith("aria-label", tr("Киль в полёте. Вращение мышью, масштаб колесом, перемещение с Shift."));
  // On every render of the bridge, not once at the mounting of the scene.
  expect(bridgeSource).toContain("useEffect(() => nameScene(canvas.current));");
});
