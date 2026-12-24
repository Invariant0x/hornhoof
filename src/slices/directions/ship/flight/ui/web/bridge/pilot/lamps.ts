import * as T from "three";
import { film } from "./film";
import { scatter } from "./scatter";

type Point = readonly [number,number,number];
export const toDeck = ([x,y,z]:Point)=>new T.Vector3(x,z,-y);

// All practicals have a matching fixture in the dry-fitted model.
const fittings: readonly (readonly [number,number,number,number,number,number])[] = [
  [-1.47,2.10,1.56,1.22,0xffce93,2.2],
  [-1.46,-3.51,1.24,1.21,0xffbd7a,2.2],
  [-1.46,-1.72,1.35,1.24,0xffce93,1.93],
  [1.32,-2.55,2.08,1.83,0xffcf9c,2.65],
  [1.47,-4.31,1.69,1.51,0xffc38a,2.1],
  [1.16,2.14,1.54,.47,0xbdcdca,1.87],
  [0,4.13,2.05,2.5,0xffca91,3.19],
  [.04,.04,2.15,1.76,0xffd1a3,3.36],
];

function practical(scene:T.Object3D,position:Point,target:Point,power:number,aperture:number,tint:number){
  const light=new T.SpotLight(tint,power * film.cabin.practicals,2.85,aperture,.64,2);
  light.position.copy(toDeck(position));
  light.target.position.copy(toDeck(target));
  light.castShadow=true;
  light.shadow.mapSize.set(512,512);
  light.shadow.camera.near=.055;
  light.shadow.camera.far=2.85;
  light.shadow.normalBias=.0029;
  light.shadow.bias=-.00032;
  light.shadow.radius=3.2;
  scene.add(light,light.target);
  return light;
}

export function pilotLamps(parent:T.Object3D) {
  const rig=new T.Group();
  const local=[
    practical(rig,[-1.6,-1.73,1.164],[-1.37,-1.844,.72],.77,1.09,0xffc16c),
    practical(rig,[-1.71,-3.50,1.251],[-1.41,-4.04,.62],1.18,1.16,0xffb36a),
    practical(rig,[-1.62,2.16,1.54],[-1.57,2.42,.79],1.14,1.14,0xffd694),
  ];
  const fixtures=fittings.map(([x,y,z,power,tint,reach])=>{
    const lamp=new T.PointLight(tint,power,reach,1.72);
    lamp.position.copy(toDeck([x,y,z]));
    rig.add(lamp);
    return {lamp,power};
  });
  parent.add(rig);
  const diffuse = scatter(rig, [
    [-1.808,1.353,3.503,.49,0xffbb77], [-1.64,1.194,1.736,.48,0xffca89],
    [-1.608,1.532,-2.16,.39,0xffd3a1],
  ]);
  return {
    set(strength:number,empty=false,portVisibility=1){
      rig.visible=!empty;
      diffuse.set(portVisibility);
      for(const {lamp,power} of fixtures)lamp.intensity=power*strength;
    },
    dispose(){
      for(const lamp of local)lamp.dispose();
      diffuse.dispose();
      rig.removeFromParent();
    }
  };
}
