import * as T from "three";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "three/examples/jsm/libs/meshopt_decoder.module.js";
import finishUrl from "../assets/models/finishes.png";
import plateUrl from "../assets/models/plates.png";
import expansionUrl from "../assets/models/expansion.glb?url";
import modelUrl from "../assets/models/keel.glb?url";
import type { AssemblyPlan } from "./assemblyPlan";

type Model = "hull" | "extension";
type Status = "empty" | "loading" | "ready" | "failed";
type Paint = { finishes: T.Texture; plates: T.Texture };

function paint(loading: T.LoadingManager, anisotropy: number): Paint {
  const loader = new T.TextureLoader(loading);
  const finishes = loader.load(finishUrl);
  finishes.wrapS = finishes.wrapT = T.RepeatWrapping;
  finishes.anisotropy = 4;
  const plates = loader.load(plateUrl);
  plates.flipY = false;
  plates.anisotropy = Math.min(anisotropy, 8);
  return { finishes, plates };
}

// In the offline bundle the GLB is already in memory. Avoid parsing tens
// of megabytes as a URL when the platform has a native base64 decoder.
function readModel(
  loader: GLTFLoader, model: Model, done: (asset: { scene: T.Group }) => void, fail: () => void,
) {
  const url = model === "hull" ? modelUrl : expansionUrl;
  if (!url.startsWith("data:") || !("fromBase64" in Uint8Array)) {
    loader.load(url, done, undefined, fail);
    return;
  }
  const decode = Uint8Array.fromBase64 as (value: string) => Uint8Array<ArrayBuffer>;
  const bytes = decode(url.slice(url.indexOf(",") + 1));
  loader.manager.itemStart(model);
  loader.parse(bytes.buffer, "", (asset) => {
    done(asset);
    loader.manager.itemEnd(model);
  }, fail);
}

// The original room system owns its large finish maps and its loading barrier.
// A late response to a cancelled dock preview cannot activate or fail pilot 01.
export function assemblyAssets(
  anisotropy: number,
  prepare: (loader: GLTFLoader) => void,
  install: (asset: T.Group, secondary: boolean, paint: Paint) => void,
  release: (root: T.Group) => void,
) {
  const status: Record<Model, Status> = { hull: "empty", extension: "empty" };
  let maps: Paint | undefined;
  let disposed = false;

  function request(model: Model) {
    if (status[model] !== "empty") return;
    status[model] = "loading";
    const manager = new T.LoadingManager();
    const fail = () => { status[model] = "failed"; };
    manager.onError = fail;
    manager.onLoad = () => {
      if (status[model] === "loading") status[model] = "ready";
    };
    const shared = (maps ??= paint(manager, anisotropy));
    const loader = new GLTFLoader(manager).setMeshoptDecoder(MeshoptDecoder);
    prepare(loader);
    readModel(loader, model, ({ scene }) => {
      if (disposed) return release(scene);
      try {
        install(scene, model === "extension", shared);
      } catch (error) {
        console.error(error);
        release(scene);
        fail();
      }
    }, fail);
  }

  return {
    prepare(view: AssemblyPlan): Status {
      if (view.starter || disposed) return "empty";
      request("hull");
      if (view.needExtra) request("extension");
      return status.hull === "ready" && view.hasExtra ? status.extension : status.hull;
    },
    dispose() {
      disposed = true;
      maps?.finishes.dispose();
      maps?.plates.dispose();
    },
  };
}
