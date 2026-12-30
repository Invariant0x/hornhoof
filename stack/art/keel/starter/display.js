import {batchSurfaces,installSection,pilotLamps} from '../../../../src/slices/directions/ship/flight/ui/web';
import * as T from 'three';
import { paint } from './render.js';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js';

// Viewer presets are in the fabrication coordinates, in metres.
const VIEWS = {
  open: [[19,-9,20],[0,-.84,.78],17.12,9.24],
  vertical: [[5.2,-21,25],[0,-1,.9],10.27,14.83],
  hull: [[17,-15,11],[0,-1.02,.89],18.2,9.4],
  nose: [[6.6,12.4,4.1],[0,4.52,1.24],9.65,5.72],
  belly: [[-15,-15,-9],[0,-.62,.58],17.7,10.6],
  cut: [[0,-30,45],[0,-1.27,.88],8.01,14.91],
  top: [[0,-.65,140],[0,-.64,0],7.7,15.5],
  deck: [[11,-16,20],[0,-.69,.82],15.1,12.7],
  pilot: [[.032,3.62,1.205],[.032,5.02,1.076],2.86,1.61],
  helm: [[.93,1.95,1.98],[0,4.33,.98],3.91,2.29],
  archive: [[-.48,.31,3.22],[1.54,2.46,.85],3.37,2.73],
  suit: [[-.83,-.82,1.81],[1.60,-2.36,1.24],3.55,2.95],
  berth: [[.955,-2.96,1.51],[-1.58,-3.41,.89],5.17,2.80],
  desk: [[.07,-.59,1.63],[-1.43,-1.97,.91],2.23,1.67],
  water: [[1.12,.92,1.73],[-1.57,2.36,.91],3.5,2.7],
  supply: [[-.25,-3.04,1.50],[1.53,-4.31,.78],2.68,2.23],
  inside: [[0,-5.51,1.66],[0,2.71,1.14],10.7,6.25],
  L: [[-7.69,2.34,2.7],[-2.48,0,1.15],5.26,3.86],
  R: [[7.69,-2.34,2.7],[2.48,0,1.15],5.26,3.86],
  Aft: [[.94,-13.9,2.48],[0,-6.26,1.13],6.73,4.31],
  drives: [[4.37,-15.6,3.62],[0,-6.12,.95],8.69,4.9],
};
const small = ['Keepsakes','RawSupplies','Cargo','Emergency'];
const fixed = ['Helm','Seat','Cryo','Eva','Service','Nook','Bunk','Table'];
const sides = ['L','R','Aft'];
const coords = ([x,y,z]) => new T.Vector3(x,z,-y);
const mobile = () => innerHeight > innerWidth * 1.1;

function binary(base64) {
  const str=atob(base64);
  const bytes=new Uint8Array(str.length);
  for (let i=0;i<str.length;i++) bytes[i]=str.charCodeAt(i);
  return bytes.buffer;
}

async function loadParts(assets) {
  const loader=new GLTFLoader().setMeshoptDecoder(MeshoptDecoder);
  const images=new T.TextureLoader();
  const [main,gauge,sky,finish]=await Promise.all([
    loader.parseAsync(binary(assets.keel),''),
    loader.parseAsync(binary(assets.gauge),''),
    images.loadAsync('data:image/jpeg;base64,'+assets.sky),
    images.loadAsync('data:image/png;base64,'+assets.finish),
  ]);
  sky.mapping=T.EquirectangularReflectionMapping;
  sky.colorSpace=T.SRGBColorSpace;
  finish.wrapS=finish.wrapT=T.RepeatWrapping;
  finish.flipY=false;
  finish.anisotropy=4;
  main.scene.add(gauge.scene);
  const parts={};
  main.scene.traverse(node=>{
    if(node.userData.assembly) parts[node.userData.assembly]=node;
  });
  batchSurfaces(main.scene,finish);
  for (const id of ['Roof','Gauge','EngineL','EngineR',...small,...fixed,...sides.map(s=>'Door'+s)]){
    if(!parts[id]) throw new Error('Missing joint '+id);
  }
  const cut=installSection(main.scene);
  return {root:main.scene,parts,sky,cut};
}

function setupLighting(scene,renderer) {
  const pmrem=new T.PMREMGenerator(renderer);
  const room=new RoomEnvironment();
  const environment=pmrem.fromScene(room,.047);
  scene.environment=environment.texture;
  room.dispose();
  pmrem.dispose();
  const key=new T.DirectionalLight(0xffceb1,1.21);
  key.position.set(-6,11,-6);
  key.castShadow=true;
  const side=innerWidth<700?1024:2048;
  key.shadow.mapSize.set(side,side);
  Object.assign(key.shadow.camera,{left:-9,right:9,bottom:-9,top:9,near:.4,far:30});
  key.shadow.camera.updateProjectionMatrix();
  key.shadow.normalBias=.009;
  key.shadow.bias=-.00012;
  key.shadow.radius=3.4;
  const fill=new T.DirectionalLight(0xabccff,1.02);
  fill.position.set(9,4,2.8);
  const rim=new T.DirectionalLight(0xffcf9f,1.23);
  rim.position.set(.5,2,12);
  const bow=new T.DirectionalLight(0xc2e0ff,.89);
  bow.position.set(1.2,3.1,-8);
  scene.add(key,fill,rim,bow,new T.HemisphereLight(0xfde2ca,0x929fc5,.54));
  const lamps=pilotLamps(scene);
  return (inside,open,empty)=>{
    lamps.set(inside?1.08:open?1.53:1.,empty);
    bow.intensity=inside?.17:.89;
    key.shadow.intensity=open?0:1;
    key.intensity=inside?.61:open?.37:1.32;
    fill.intensity=inside?.53:open?.71:1.24;
    rim.intensity=inside?.51:open?.93:1.31;
    scene.environmentIntensity=inside ? .19 : open ? .165 : .22;

  };
}

function jet(x,y,z){
  // Integrate an axial column, including from behind the bell. No flat streak
  // rotates towards the viewer when the module turns.
  const material=new T.ShaderMaterial({
    transparent:true,blending:T.AdditiveBlending,depthWrite:false,side:T.BackSide,
    vertexShader:`varying vec3 exitP;
      void main(){
        exitP=position;
        gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);
      }`,
    fragmentShader:`uniform mat4 modelMatrix; varying vec3 exitP;
      void main(){
        vec3 eye=cameraPosition-modelMatrix[3].xyz;
        vec3 ray=normalize(exitP-eye);
        vec3 start=exitP+ray*.001;
        vec3 reach=abs((start+sign(ray)*vec3(.89,.89,1.73))/max(abs(ray),vec3(.00001)));
        float stepL=min(min(reach.x,reach.y),reach.z)/29.;
        vec2 sum=vec2(0.);
        for (int i=0;i<29;i++){
          vec3 q=exitP-(float(i)+.5)*stepL*ray;
          float t=max(0.,q.z+1.73);
          float r=dot(q.xy,q.xy);
          sum+=exp(-r/(vec2(.012,.064)+.025*t)-vec2(3.75,1.85)*t)*stepL;
        }
        vec3 col=vec3(.53,1.52,3.6)*sum.x*3.45+vec3(.035,.55,1.85)*sum.y;
        gl_FragColor=vec4(col,1.);
        #include <tonemapping_fragment>
        #include <colorspace_fragment>
      }`,
  });
  const box=new T.Mesh(new T.BoxGeometry(1.78,1.78,3.46),material);
  box.position.set(x,y,z+1.73);
  return box;
}

function berthHinge(berth,axis,renderer,paintFrame){
  const pivot=coords(axis.pivot);
  const shaft=new T.Group();
  shaft.position.copy(pivot);
  berth.parent.add(shaft);
  shaft.add(berth);
  berth.position.sub(pivot);
  let frame=0;
  return folded=>{
    cancelAnimationFrame(frame);
    const angle=folded ? axis.travel*Math.PI/180 : 0;
    const initial=shaft.rotation.z;
    if(angle===initial)return;
    const start=performance.now();
    const quick=matchMedia('(prefers-reduced-motion: reduce)').matches;
    function tick(t){
      const p=quick ? 1 : Math.min(1,(t-start)/680);
      shaft.rotation.z=p===1 ? angle : initial+(angle-initial)*p*p*(3.-2.*p);
      renderer.shadowMap.needsUpdate=true;
      if(p<1){
        paintFrame.move();
        frame=requestAnimationFrame(tick);
      }else paintFrame.settleCamera();
    }
    tick(start);
  };
}

function angle(state) {
  if(state.tab==='view'&&state.view==='hull'&&mobile())return 'vertical';
  if(state.tab==='view') return state.view==='open'&&mobile()?'cut':state.view;
  if(state.tab==='layers') return mobile()?'cut':'deck';
  if(state.tab==='port') return state.port;
  if(state.tab==='equipment') return state.equipment;
  if(state.tab==='home') return state.home;
  return 'drives';
}

function setAssembly(parts,state,view,jets,datums){
  const layers=state.tab==='layers' ? state.layers : 'items';
  for (const id of small) parts[id].visible=layers==='items';
  for (const id of fixed) parts[id].visible=layers!=='frame';
  const inPort=state.tab==='port';
  parts.Roof.visible=['hull','vertical','nose','belly','inside','pilot','helm','suit','berth','desk','water','supply','L','R','Aft','drives'].includes(view);
  for (const side of sides) parts['Door'+side].visible=!inPort || state.port!==side || state.mount==='shut';
  parts.Gauge.visible=inPort && state.mount==='fit';
  parts.Gauge.rotation.y={L:0,R:Math.PI,Aft:Math.PI/2}[state.port];
  const centred=coords(datums.ports.L.hatch.centre).applyQuaternion(parts.Gauge.quaternion);
  parts.Gauge.position.copy(coords(datums.ports[state.port].hatch.centre)).sub(centred);
  for (const s of ['L','R']){
    parts['Engine'+s].visible=state.tab!=='drives'||state[s];
    jets[s].visible=parts['Engine'+s].visible && !inPort && state.tab!=='drives' && view!=='top';
  }
}

function frameCamera(canvas,camera,controls,state){
    const view=angle(state);
    const [eye,subject,w,h]=VIEWS[view];
    const width=canvas.clientWidth, height=canvas.clientHeight;
    if(!width||!height)return;
    camera.position.copy(coords(eye));
    controls.target.copy(coords(subject));
    const d=camera.position.distanceTo(controls.target);
    const upper=document.querySelector('header').getBoundingClientRect().bottom+7;
    const lower=height-document.querySelector('footer').getBoundingClientRect().top+6;
    const side=width<721?24:100;
    const usable=Math.max(height*.48,height-upper-lower)*.949;
    let span=Math.max(w/(width-side),h/usable)*height;
    if(['equipment','home'].includes(state.tab)) span=Math.min(span,2.20*d);
    camera.fov=2*Math.atan(span/(2*d))*180/Math.PI;
    camera.aspect=width/height;
    camera.setViewOffset(width,height,0,(lower-upper)/2,width,height);
    camera.updateProjectionMatrix();
    controls.update();
  }
export async function display(canvas,assets) {
  const renderer=new T.WebGLRenderer({canvas,antialias:false,powerPreference:'high-performance'});
  renderer.outputColorSpace=T.SRGBColorSpace;
  renderer.toneMapping=T.ACESFilmicToneMapping;
  renderer.toneMappingExposure=1.02;
  renderer.shadowMap.enabled=true;
  renderer.shadowMap.type=T.PCFShadowMap;
  renderer.shadowMap.autoUpdate=false;
  const {root,parts,sky,cut}=await loadParts(assets);
  const scene=new T.Scene();
  scene.background=sky;
  scene.backgroundIntensity=.8;
  scene.backgroundRotation.set(.42,-.68,-.29);
  scene.add(root);
  const light=setupLighting(scene,renderer);
  const jets={};
  for (const s of ['L','R']){
    jets[s]=jet(...coords(assets.dimensions.engines[s].exit).toArray());
    scene.add(jets[s]);
  }
  const camera=new T.PerspectiveCamera(32,1,.03,600);
  const controls=new OrbitControls(camera,canvas);
  controls.minDistance=.22;
  controls.maxDistance=235;
  controls.zoomToCursor=true;
  controls.enableDamping=false;
  let inspect=false;
  const paintFrame=paint(renderer,scene,camera,()=>cut(camera.position,inspect?1:0));
  const fold=berthHinge(parts.Bunk,assets.dimensions.berth,renderer,paintFrame);
  controls.addEventListener('change',paintFrame.move);
  let state;
  function fit(){
    frameCamera(canvas,camera,controls,state);
    paintFrame.settleCamera();
  }
  function update(next,move=true) {
    state=next;
    inspect=state.tab==="layers"||state.tab==="view"&&state.view==="open";
    setAssembly(parts,state,angle(state),jets,assets.dimensions);
    light(state.tab==='equipment'||state.tab==='home',!parts.Roof.visible,!parts.Helm.visible);
    fold(state.folded);
    renderer.shadowMap.needsUpdate=true;
    if(move) fit();
    else paintFrame.settleCamera();
  }
  function resize(){
    paintFrame.resize();
    if(state)fit();
  }
  resize();
  window.addEventListener('resize',resize);
  function zoom(dir){
    if(dir>0) controls.dollyIn(.81);
    else controls.dollyOut(.81);
    controls.update();
  }
  function rotate(x,y) {
    controls.rotateLeft(x*.18);
    controls.rotateUp(y*.18);
    controls.update();
  }
  return {update,fit,zoom,rotate};
}
