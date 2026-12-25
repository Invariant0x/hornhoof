import * as T from 'three';
import { film } from './film';
import { sectionProfile } from './section';
import {mergeGeometries} from 'three/addons/utils/BufferGeometryUtils.js';

// Only merge surfaces on the same physical part, never the two sides of a joint.
// The glTF preserves the original editable palette. The viewer can draw all
// of a pod's sheet metal, insulation and fittings in one call.
type Fitting = T.Mesh<T.BufferGeometry,T.MeshStandardMaterial>;
// Colours in the GLB are linear reflectances. Reduce chroma on painted
// panels and exposed copper, preserving the untouched personal equipment.
function alloy(material: T.MeshStandardMaterial) {
  const finish = material.userData.finish;
  const c = material.color.clone();
  if (finish === "metal" || finish === "paint") {
    const neutral = c.r * .2126 + c.g * .7152 + c.b * .0722;
    const caution = finish === "paint" && c.r > c.b * 3;
    c.lerp(new T.Color().setScalar(neutral), 1 - film.stock.saturation);
    if (caution) c.multiplyScalar(.64);
  }
  return c.toArray().map(v => Math.round(T.MathUtils.clamp(v, 0, 1) * 65535));
}

function surfaceParameters(mesh:Fitting) {
  const geometry=mesh.geometry;
  const material=mesh.material;
  const count=geometry.getAttribute("position").count;
  const rgb=new Uint16Array(3*count);
  const pbr=new Uint8Array(4*count);
  const kind=material.userData.finish as "metal"|"leather"|"paint"|"fabric"|"rubber";
  const deck=material.name.startsWith('hull_deck');
  const grain=deck ? .78 : ({rubber:.08,leather:.23,fabric:.41,paint:.73,metal:1}[kind]??.4);
  const color=alloy(material);
  const pattern=deck ? 1 : kind==='fabric' ? .33 : kind==='leather' ? .54 : 0;
  const metal = kind === "paint" || kind === "metal";
  const rough = material.roughness * (metal ? film.stock.roughness : 1);
  const params=[material.metalness,rough,grain,pattern].map(v=>Math.round(255*v));
  for(let index=0;index<count;index++){
    rgb.set(color,3*index);
    pbr.set(params,4*index);
  }
  geometry.setAttribute('color',new T.Uint16BufferAttribute(rgb,3,true));
  geometry.setAttribute('coating',new T.Uint8BufferAttribute(pbr,4,true));
  return geometry;
}

function rolledMetal(finish:T.Texture,source:T.MeshStandardMaterial,side:T.Side) {
  // The mill finish tiles in metres on UV0. The unique baked bevels share
  // UV1 with occlusion. Both are standard map slots, also on disposal.
  const relief=source.normalMap;
  const material=new T.MeshStandardMaterial({
    vertexColors:true,normalMap:relief ?? finish,aoMap:source.aoMap,side,shadowSide:T.DoubleSide,
    roughnessMap:relief ? finish : null,
  });
  material.normalScale.copy(source.normalScale);
  material.defines={...material.defines,USE_PACKED_NORMALMAP:1};
  const sheet=relief ? "roughnessMap" : "normalMap";
  material.onBeforeCompile=shader=>{
    shader.vertexShader='attribute vec4 coating; varying vec4 properties;\n'+
      shader.vertexShader.replace('#include <color_vertex>','#include <color_vertex>\nproperties=coating;');
    shader.fragmentShader='varying vec4 properties;\n'+shader.fragmentShader
    .replace('#include <metalnessmap_fragment>','float metalnessFactor = properties.x;')
    .replace('#include <roughnessmap_fragment>',`
      vec2 coords = ${relief ? "vRoughnessMapUv" : "vNormalMapUv"};
      vec4 stock = texture2D(${sheet}, coords);
      vec4 handling = texture2D(${sheet}, coords * .183 + vec2(.17,.73));
      vec4 shear = texture2D(${sheet}, coords * vec2(1.14,.093) + vec2(.45,.21));
      float wear = clamp(1.45 * (stock.a - .5) + 2.7 * (handling.a - .5) + 1.35 * (shear.a - .5), -.44,.38);
      float mill = properties.z;
      float roughnessFactor = clamp(properties.y + ((stock.b-.59) * 1.65 - wear * .31) * mill, .142,.95);
      diffuseColor.rgb *= 1. + wear * mill;
      vec2 impression = (shear.rg - .5) * mill * .58;
      if (properties.w > .95) {
        // The broad central walking lane and cross-aisle polish first. The
        // real plate seams and fasteners stay readable at normal game zoom.
        vec2 deck = abs(coords * 1.10);
        float traffic = 1. - smoothstep(.16,.88,min(deck.x,deck.y));
        float buff = traffic * (.78 + .52 * wear);
        diffuseColor.rgb *= vec3(.85,.883,.87) + buff * .105;
        roughnessFactor = clamp(roughnessFactor - .177 * buff + .06, .265, .79);
        impression += vec2(shear.r-.5, .14*(shear.g-.5)) * .89;
      } else if (properties.w>.2){
        vec2 threads=coords*314.;
        float vis=1.-smoothstep(.15,.49,max(fwidth(threads.x),fwidth(threads.y)));
        vec2 grainC=sin(6.283185*threads);
        float textureTone=texture2D(${sheet},coords*.32).a;
        diffuseColor.rgb*=.94+.15*textureTone+vis*.10*grainC.x*grainC.y;
        impression=.085*vis*grainC;
      }`)
    .replace('#include <normal_fragment_maps>',`
      vec2 grain=(stock.rg*2.-1.)*properties.z*${(2 * film.stock.grain).toFixed(3)} + impression;
      #ifdef USE_ROUGHNESSMAP
        vec3 edge = texture2D(normalMap, vNormalMapUv).xyz * 2. - 1.;
        // A near-grazing projection or a missed ray must not invert the surface.
        vec2 slope = (edge.xy - vec2(1./255.)) * normalScale * smoothstep(.18,.65,edge.z);
        // The stored tangents belong to the bake (UV1). The grain follows
        // the separate sheet coordinates (UV0), even across rotated charts.
        vec3 px = cross(-dFdy(vViewPosition), normal);
        vec3 py = cross(normal, -dFdx(vViewPosition));
        vec3 u = px*dFdx(coords.x) + py*dFdy(coords.x);
        vec3 v = px*dFdx(coords.y) + py*dFdy(coords.y);
        float len2 = max(dot(u,u), dot(v,v));
        vec3 brush = len2 > 0. ? (u*grain.x + v*grain.y)*inversesqrt(len2) : vec3(0.);
        normal = normalize(normal + tbn[0]*slope.x + tbn[1]*slope.y + brush*faceDirection);
      #else
        normal = normalize(tbn*vec3(grain,sqrt(saturate(1.-dot(grain,grain)))));
      #endif
      // Stabilise unresolved tool marks instead of turning them into sparks.
      vec3 dx = dFdx(normal), dy = dFdy(normal);
      roughnessFactor = sqrt(min(1.,roughnessFactor*roughnessFactor+
                              min(.062,.12*max(dot(dx,dx),dot(dy,dy)))));`)
    .replace('#include <aomap_fragment>',`
      #include <aomap_fragment>
      #ifdef USE_AOMAP
        reflectedLight.directDiffuse*=mix(1.,ambientOcclusion,.66);
        reflectedLight.directSpecular*=mix(1.,ambientOcclusion,.56);
      #endif`);
  };
  return material;
}

const aperture: Record<string, [number, number]> = {
  lamp: [0xffd5a4, 3.8], amber: [0xffc580, 2.1], cyan: [0xbadada, 1.33],
  plasma: [0xb7ecf3, 5.7], podIon: [0x8dcbd3, 1.69], filament: [0xffdfad, 3.34],
};

function prepare(mesh:Fitting){
  const mat=mesh.material;
  mesh.castShadow=mesh.receiveShadow=!mat.transparent;
  if(mat.transparent){
    mat.depthWrite=false;
    mat.side=T.FrontSide;
    mat.opacity=mat.name==='glass' ? .236 : .16;
    mat.color.lerp(new T.Color(0x425352), .56);
    mat.roughness = .102;
    return false;
  }
  if(mat.name==='screen'){
    mat.roughness=.67;
    mat.metalness=.015;
    mat.emissiveIntensity=.41;
  }
  if(mat.emissive.getHex()!==0){
    const emission = aperture[mat.name];
    if (emission) {
      const [tint, flux] = emission;
      mat.emissive.setHex(tint);
      mat.color.setHex(tint).multiplyScalar(.26);
      mat.emissiveIntensity = flux;
    }
    return false;
  }
  return true;
}

export function batchSurfaces(root:T.Group,finish:T.Texture){
  const batches=new Map<T.Object3D,Fitting[]>();
  root.traverse(node=>{
    if(!(node instanceof T.Mesh)||!prepare(node as Fitting)||!node.parent)return;
    const key=node.parent;
    if(!batches.has(key))batches.set(key,[]);
    batches.get(key)!.push(node as Fitting);
  });
  const shared=new Map<string,T.MeshStandardMaterial>();
  for(const [parent,meshes] of batches){
    const first=meshes[0]!;
    if(meshes.some(x=>!x.matrix.equals(first.matrix))) continue;
    const ao=first.material.aoMap;
    // The deck cut exposes the backs of walls and lockers. Closed fittings still cast
    // their original two-sided shadows without shading the hidden faces in the colour pass.
    const assembly=parent.userData.assembly;
    const side=assembly && !sectionProfile(assembly) ? T.FrontSide : T.DoubleSide;
    const signature=`${ao?.uuid}/${first.material.normalMap?.uuid}/${side}`;
    if(!shared.has(signature))shared.set(signature,rolledMetal(finish,first.material,side));
    const geometry=mergeGeometries(meshes.map(surfaceParameters));
    if(!geometry)throw new Error('Unequal surface layers on '+parent.name);
    for(const mesh of meshes){
      if(mesh!==first) parent.remove(mesh);
      mesh.geometry.dispose();
    }
    first.geometry=geometry;
    first.material=shared.get(signature)!;
  }
}
