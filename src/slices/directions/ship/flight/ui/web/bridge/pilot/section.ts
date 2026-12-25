import * as T from "three";
import {coaming} from "./coaming";

// The pressure hull is Y-up glTF. The fore windows face -Z, the two
// bores face -X/+X and the drive end faces +Z. An oblique camera lowers
// both adjacent panels. Straight down, neither is in front of the viewer.
type Edge = readonly [number,number,number];
const port: Edge = [-1,0,.46];
const starboard: Edge = [1,0,.46];
const nose: Edge = [0,-1,.52];
const rear: Edge = [0,1,.55];
const walls: Partial<Record<string,Edge>> = {
  PortWall:port, HatchL:port, DoorL:port,
  StarboardWall:starboard, HatchR:starboard, DoorR:starboard,
  Bow:nose, Glass:nose, AftWall:rear, HatchAft:rear, DoorAft:rear,
};

// A rack, cupboard or pressure suit is lifted out of the section as a
// whole. This keeps the cut from leaving half a glove or lamp in midair.
const cabinets = new Set(["Service","RawSupplies","Nook","Emergency","Eva","Cargo","Cryo"]);
/** Only these parts lose triangles to the moving section plane and expose their inner faces. */
export function sectionProfile(assembly: string): Edge | "cabinet" | undefined {
  return cabinets.has(assembly) ? "cabinet" : walls[assembly];
}

const up = new T.Vector3(0,1,0);
export function reveal(incidence:number,opening:number) {
  return T.MathUtils.smoothstep(incidence,.02,.39)*T.MathUtils.smoothstep(opening,0,1);
}

function sectionPoints(mesh:T.Mesh,assembly:string){
  const geometry=mesh.geometry;
  const pos=geometry.getAttribute("position");
  const profile=sectionProfile(assembly);
  const points=new Int16Array(pos.count*4);
  const p=new T.Vector3();
  // Store decoded local height once. Use the glTF transform here: source
  // positions are quantised and are not directly expressed in metres.
  if(profile)for(let i=0;i<pos.count;i++){
    p.fromBufferAttribute(pos,i).applyMatrix4(mesh.matrixWorld);
    const offset=4*i;
    if(profile!=="cabinet"){
      points[offset]=profile[0];
      points[offset+1]=profile[1];
      points[offset+2]=Math.round(p.y*1000);
      // Retain the drive roots underneath the structural cut.
      const drive=assembly==="AftWall"&&Math.abs(p.x)>1.13;
      points[offset+3]=drive?1140:Math.round(profile[2]*1000);
    }else{
      points[offset]=Math.sign(p.x);
      const counter=(assembly==="Service"&&p.x<0)||assembly==="Nook";
      points[offset+2]=counter?Math.round(p.y*1000):2050;
      points[offset+3]=counter?1010:910;
    }
  }
  geometry.setAttribute("pilotEdge",new T.Int16BufferAttribute(points,4));
}

function sectionShader(mat:T.Material,view:T.Vector4){
  const before=mat.onBeforeCompile;
  const key=mat.customProgramCacheKey();
  mat.customProgramCacheKey=()=>key+"-pilot-section";
  mat.onBeforeCompile=(shader,renderer)=>{
    before.call(mat,shader,renderer);
    shader.uniforms.pilotView={value:view};
    shader.vertexShader=`
      attribute vec4 pilotEdge;
      uniform vec4 pilotView;
      varying float pilotHeight;
    `+shader.vertexShader.replace("#include <begin_vertex>",`
      #include <begin_vertex>
      float seen=dot(pilotView.xz,pilotEdge.xy);
      float amount=smoothstep(.02,.39,seen)*smoothstep(0.,1.,pilotView.w);
      pilotHeight=mix(3440.,pilotEdge.w,amount)-pilotEdge.z;
    `);
    shader.fragmentShader="varying float pilotHeight;\n"+shader.fragmentShader.replace(
      "#include <clipping_planes_fragment>",
      "#include <clipping_planes_fragment>\nif(pilotHeight<0.) discard;"
    );
  };
}

export function installSection(root:T.Group, shadow?: T.MeshDepthMaterial) {
  const view=new T.Vector4(0,1,0,0);
  const direction=new T.Vector3();
  const touched=new Set<T.Material>();
  if (shadow) sectionShader(shadow, view);
  root.updateMatrixWorld(true);
  root.traverse(node=>{
    if(!(node instanceof T.Mesh))return;
    let parent:T.Object3D|null=node;
    while(parent&&!parent.userData.assembly)parent=parent.parent;
    sectionPoints(node,parent?.userData.assembly??"");
    if (shadow && node.castShadow) node.customDepthMaterial = shadow;
    const mat=node.material as T.Material;
    if(touched.has(mat))return;
    touched.add(mat);
    sectionShader(mat,view);
  });
  const closeEdges=coaming(root);
  return (worldCamera:T.Vector3,opening:number)=>{
    root.worldToLocal(direction.copy(worldCamera)).normalize();
    if(direction.dot(up)<-.05)opening=0;
    view.set(direction.x,direction.y,direction.z,opening);
    const height=(wall:Edge)=>T.MathUtils.lerp(3.44,wall[2],reveal(direction.x*wall[0]+direction.z*wall[1],opening));
    closeEdges(height(port),height(starboard),height(rear),height(nose));
    return view;
  };
}
