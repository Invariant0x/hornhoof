import * as T from "three";
import type { Panorama } from "../cosmos/panorama";
import { film } from "./film";
import { deckReflection } from "./reflections";
import { sunlight } from "./sun";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { MeshoptDecoder } from "three/addons/libs/meshopt_decoder.module.js";
import type { Yard } from "../orbit";
import type { Plan } from "../plan";
import type { Equipment } from "../hull/profile";
import asset from "../../assets/models/pilot-01.glb?url";
import { batchSurfaces } from "./coatings";
import { installSection, reveal } from "./section";
import { pilotLamps } from "./lamps";

// Older persisted joints belong to the first-generation room frames. Never
// reinterpret their coordinates or write a new ship plan. The furniture of this
// cabin is part of its model: a table the crew has moved does not bring the
// first-generation ship back.
export function usesPilot01(plan:Plan,yard?:Yard) {
  return plan.ids.length===1 && plan.ids[0]===1 && !plan.links.length &&
    !yard?.placement && !yard?.selection && !yard?.site && !yard?.busy;
}

export function pilotFrame(frame:Equipment):Equipment {
  const {x,y}=frame.modules[0]!;
  const tail=x-7.85, bow=x+6.64;
  return {
    ...frame,
    modules:[{...frame.modules[0]!,x:x+.32,d:5.2,w:12.64}],
    thrusters:[-1,1].map(sign=>({x:tail,y:y+sign*1.69,z:.51,radius:.43})),
    tail,bow,length:bow-tail,maxSpan:4.2
  };
}

// Both nozzles share these materials, separate from the navigation lamps.
export function enginePower(root: T.Group) {
  const emitters = new Map<T.MeshStandardMaterial, { color: T.Color; intensity: number }>();
  root.traverse((node) => {
    if (!(node instanceof T.Mesh)) return;
    const m = node.material as T.MeshStandardMaterial;
    if (m.name === "plasma" || m.name === "podIon") {
      emitters.set(m, { color: m.color.clone(), intensity: m.emissiveIntensity });
    }
  });
  let power = 1;
  return (intensity: number) => {
    if (power === intensity) return;
    power = intensity;
    for (const [m, saved] of emitters) {
      m.emissiveIntensity = saved.intensity * power;
      m.color.copy(saved.color).multiplyScalar(.048 + .952 * power);
    }
  };
}

function fitAsset(
  root: T.Group, parent: T.Group, metal: T.Texture, renderer: T.WebGLRenderer, panorama: Panorama,
) {
  const roof = root.getObjectByName("Roof");
  const props = root.getObjectByName("Keepsakes");
  if (!roof || !props) throw new Error("Keel 01: missing removable fittings");
  const finish = metal.clone();
  finish.flipY = false;
  finish.needsUpdate = true;
  batchSurfaces(root, finish);
  const depth = new T.MeshDepthMaterial({ depthPacking: T.RGBADepthPacking });
  const cut = installSection(root, depth);
  const power = enginePower(root);
  const lamps = pilotLamps(root);
  const sun = sunlight(root, renderer);
  let environment: T.WebGLCubeRenderTarget | null | undefined;
  root.rotation.y = -Math.PI / 2;
  parent.add(root);
  return {
    root,
    // Called after the sky loader's barrier, including when the GLB won the race.
    prepare() {
      if (environment !== undefined) return;
      try {
        environment = deckReflection(renderer, panorama, root);
      } catch (error) {
        // Keep direct illumination and the berth even if HDR targets are unavailable.
        environment = null;
        console.warn("Could not filter the Keel 01 reflection", error);
        return;
      }
      const target = environment;
      root.traverse(node => {
        if (!(node instanceof T.Mesh) || !(node.material instanceof T.MeshStandardMaterial)) return;
        const mat = node.material;
        mat.envMap = target.texture;
        mat.envMapIntensity = mat.transparent ? film.reflection.glass : film.reflection.body;
      });
    },
    update(camera: T.Camera, opening: number, items: boolean, intensity: number) {
      power(intensity);
      props.visible = !items;
      roof.visible = opening < .93;
      roof.position.y = opening * .75;
      const view = cut(camera.position, opening);
      lamps.set(T.MathUtils.lerp(film.cabin.closed, film.cabin.open, opening), false, 1 - reveal(-view.x, view.w));
      sun.update(view, roof.visible);
    },
    get berth() {
      return { home: root.position, reflection: environment?.texture ?? null };
    },
    dispose() {
      lamps.dispose();
      sun.dispose();
      depth.dispose();
      // Detach the borrowed reflection before the general scene disposer runs.
      root.traverse(node => {
        if (node instanceof T.Mesh && node.material instanceof T.MeshStandardMaterial) node.material.envMap = null;
      });
      environment?.dispose();
    },
  };
}

export function pilotCabin(
  parent:T.Group,metal:T.Texture,renderer:T.WebGLRenderer,panorama: Panorama,disposeTree:(o:T.Object3D)=>void,
  onChange:()=>void,
) {
  let model:ReturnType<typeof fitAsset>|undefined;
  let pending=false,failed=false,disposed=false;
  function request(){
    if(model||pending||failed)return;
    pending=true;
    const loader=new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
    loader.load(asset,({scene})=>{
      if(disposed){disposeTree(scene);return;}
      try{
        model=fitAsset(scene,parent,metal,renderer,panorama);
        model.root.visible=false;
      }catch(error){
        failed=true;
        console.error("Could not assemble Keel 01",error);
        disposeTree(scene);
      }
      onChange();
    },undefined,()=>{failed=true;onChange();});
  }

  return {
    request,
    get available(){return !!model},
    get berth(){return model?.berth},
    get failed(){return failed},
    mount(frame:Equipment,show:boolean){
      if(!model)return;
      const room=frame.modules.find(r=>r.id===1);
      model.root.visible=show&&!!room;
      if(room)model.root.position.set(room.x,0,-room.y);
      if (show) model.prepare();
      renderer.shadowMap.enabled=show;
      renderer.shadowMap.autoUpdate=false;
      renderer.shadowMap.needsUpdate=show;
      renderer.toneMapping = show ? T.AgXToneMapping : T.NoToneMapping;
      renderer.toneMappingExposure = show ? film.exposure : 1;
    },
    update(camera:T.Camera,opening:number,items:boolean,intensity:number){
      model?.update(camera,opening,items,intensity);
    },
    dispose(){
      disposed=true;
      model?.dispose();
    },
  };
}
