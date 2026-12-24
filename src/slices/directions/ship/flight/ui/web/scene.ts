import * as T from "three";
import { textures, group, elevation, W, H } from "./parts";
import { lights } from "./lights";
import { hull } from "./hull";
import { interior } from "./interior";
import { people } from "./people";

export const phaseAt = (elapsed: number) => {
  const u = Math.min(1, Math.max(0, elapsed / 1.8));
  return u * u * (3 - 2 * u);
};
export type Controls = {
  entered: boolean;
  paused: boolean;
  talk: boolean;
  exterior: boolean;
  zoom: number;
  angle: number;
};
export function mount(
  el: HTMLDivElement,
  state: Controls,
  anchor: HTMLButtonElement,
) {
  const renderer = new T.WebGLRenderer({
    antialias: true,
    alpha: true,
    powerPreference: "high-performance",
  });
  const cv = renderer.domElement;
  cv.style.cssText =
    "display:block;position:absolute;inset:0;width:100%;height:100%;touch-action:pan-y";
  el.prepend(cv);
  const scene = new T.Scene(),
    ship = group(scene);
  const camera = new T.OrthographicCamera(-840, 840, 470, -470, 1, 12000);
  const t = textures(),
    setLid = hull(ship, t);
  const cabin = interior(ship, t);
  const team = people(cabin, t),
    flicker = lights(ship, t);
  t.bake(ship);
  const key = new T.DirectionalLight(0xffe7ca, 1.15);
  key.position.set(400, 1100, 460);
  scene.add(key, new T.HemisphereLight(0xd5e6ff, 0x8d7066, 0.69));
  let loaded = false;
  t.ready
    .then(() => {
      loaded = true;
      dirty = true;
    })
    .catch(() => {
      el.dispatchEvent(new Event("failed"));
    });
  const wPos = new T.Vector3();
  let w = 1,
    h = 1,
    raf = 0,
    last = 0,
    time = 0,
    elapsed = 0,
    angle = 0,
    zoom = 1,
    dirty = true,
    previous = -1;
  const size = () => {
    const rect = el.getBoundingClientRect();
    w = Math.max(rect.width, 1);
    h = Math.max(rect.height, 1);
    renderer.setPixelRatio(
      Math.min(Math.max(1.5, window.devicePixelRatio || 1), 2),
    );
    renderer.setSize(w, h, false);
    dirty = true;
  };
  const ro = new ResizeObserver(size);
  ro.observe(el);
  size();
  let drag: number | null = null,
    originX = 0,
    originY = 0;
  const pick = new T.Raycaster();
  const hit = (e: PointerEvent) => {
    const r = cv.getBoundingClientRect();
    pick.setFromCamera(
      new T.Vector2(
        ((e.clientX - r.left) / r.width) * 2 - 1,
        1 - ((e.clientY - r.top) / r.height) * 2,
      ),
      camera,
    );
    return !state.exterior && pick.intersectObject(team.mira, true).length > 0;
  };
  const down = (e: PointerEvent) => {
    if (!state.entered) return;
    cv.setPointerCapture(e.pointerId);
    originX = drag = e.clientX;
    originY = e.clientY;
  };
  const move = (e: PointerEvent) => {
    if (drag === null) {
      if (state.entered) cv.style.cursor = hit(e) ? "pointer" : "grab";
      return;
    }
    state.angle = T.MathUtils.clamp(
      state.angle + (e.clientX - drag) * 0.0005,
      -0.092,
      0.092,
    );
    drag = e.clientX;
  };
  const up = (e: PointerEvent) => {
    if (
      e.type === "pointerup" &&
      drag !== null &&
      Math.hypot(e.clientX - originX, e.clientY - originY) < 6 &&
      hit(e)
    )
      anchor.click();
    drag = null;
  };
  const wheel = (e: WheelEvent) => {
    if (!state.entered || e.ctrlKey) return;
    e.preventDefault();
    state.zoom = T.MathUtils.clamp(state.zoom - e.deltaY * 0.001, 0.76, 1.65);
  };
  cv.addEventListener("pointerdown", down);
  cv.addEventListener("pointermove", move);
  cv.addEventListener("lostpointercapture", up);
  cv.addEventListener("pointerup", up);
  cv.addEventListener("wheel", wheel, { passive: false });
  const frame = (stamp: number) => {
    raf = requestAnimationFrame(frame);
    if (!loaded || document.hidden || w < 3 || h < 3) return;
    if (!dirty && stamp - last < 1000 / 48) return;
    const dt = last ? Math.min(0.22, (stamp - last) / 1000) : 0;
    last = stamp;
    if (!state.paused) time += dt;
    const reveal = state.entered && !state.exterior;
    if (state.paused) elapsed = reveal ? 1.8 : 0;
    else elapsed = T.MathUtils.clamp(elapsed + (reveal ? dt : -dt), 0, 1.8);
    const open = phaseAt(elapsed);
    const changing =
      Math.abs(angle - state.angle) > 0.0005 ||
      Math.abs(zoom - state.zoom) > 0.0005;
    if (state.paused && !dirty && !changing && previous === open) return;
    const ease = state.paused ? 1 : 1 - Math.exp(-dt * 12);
    zoom += (state.zoom - zoom) * ease;
    angle += (state.angle - angle) * ease;
    ship.rotation.y = 0.005 * Math.sin(time * 0.58) + angle;
    ship.rotation.z = 0.003 * Math.sin(time * 0.79);
    ship.position.y = 4.2 * Math.sin(time * 0.97);
    const pitch = elevation + 0.019 * (1 - open);
    camera.position.set(0, 5400 * Math.sin(pitch), 5400 * Math.cos(pitch));
    camera.lookAt(0, 0, 0);
    const half =
      (Math.max(W / 2, ((H / 2) * w) / h) * (1.1 - 0.122 * open)) / zoom;
    camera.left = -half;
    camera.right = half;
    camera.top = (half * h) / w;
    camera.bottom = -camera.top;
    camera.updateProjectionMatrix();
    setLid(time, open);
    cabin.visible = open > 0.025;
    team.advance(time, state.talk);
    flicker(time, open);
    renderer.render(scene, camera);
    team.anchor.getWorldPosition(wPos);
    wPos.y += 66;
    wPos.project(camera);
    anchor.style.left = (wPos.x + 1) * w * 0.5 + "px";
    anchor.style.top = (1 - wPos.y) * h * 0.5 + "px";
    anchor.style.visibility = open > 0.91 ? "visible" : "hidden";
    previous = open;
    dirty = false;
  };
  raf = requestAnimationFrame(frame);
  return () => {
    cancelAnimationFrame(raf);
    ro.disconnect();
    cv.remove();
    cv.removeEventListener("pointerdown", down);
    cv.removeEventListener("pointermove", move);
    cv.removeEventListener("lostpointercapture", up);
    cv.removeEventListener("pointerup", up);
    cv.removeEventListener("wheel", wheel);
    scene.remove(ship);
    ship.traverse((o) => {
      if (
        o instanceof T.Mesh ||
        o instanceof T.Sprite ||
        o instanceof T.Points ||
        o instanceof T.Line
      ) {
        if (!(o instanceof T.Sprite)) o.geometry.dispose();
        for (const m of Array.isArray(o.material) ? o.material : [o.material]) {
          m.map?.dispose();
          m.dispose();
        }
      }
    });
    renderer.dispose();
    renderer.forceContextLoss();
  };
}
