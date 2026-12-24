import * as T from "three";

type Point = readonly [x:number,z:number];
type Boundary = readonly Point[];

// Cap the exposed section through a pressure wall. Positions are in
// the model's local frame. These are section faces, not extra exterior trim.
const left:Boundary=[[-2.282,5.46],[-2.282,-3.8]];
const right:Boundary=[[2.282,-3.8],[2.282,5.46]];
const stern:Boundary=[[-1.14,5.91],[1.14,5.91]];
const bow:Boundary=[[-2.28,-3.78],[-1.869,-5.05],[-1.1,-5.88],[1.1,-5.88],[1.869,-5.05],[2.28,-3.78]];

function edge(points:Boundary){
  const transforms:T.Matrix4[]=[];
  const colors:T.Color[]=[];
  const box=(x:number,y:number,z:number,length:number,width:number,angle:number,color:number)=>{
    const rotation=new T.Quaternion().setFromAxisAngle(new T.Vector3(0,1,0),-angle);
    transforms.push(new T.Matrix4().compose(
      new T.Vector3(x,y,z),rotation,new T.Vector3(length,.037,width)
    ));
    colors.push(new T.Color(color));
  };
  for(let i=1;i<points.length;i++){
    const [x,z]=points[i-1]!;
    const [u,v]=points[i]!;
    const dx=u-x,dz=v-z,length=Math.hypot(dx,dz);
    const angle=Math.atan2(dz,dx);
    const place=(s:number,h:number,off:number,l:number,w:number,color:number)=>
      box(x+s*dx-dz*off/length,h,z+s*dz+dx*off/length,l,w,angle,color);
    place(.5,-.008,0,length+.025,.238,0x525763);
    place(.5,.003,0,length,.113,0x1a222d);
    const count=Math.max(1, Math.floor(length/.65));
    for(let j=0;j<count;j++){
      const s=(j+.5)/count;
      place(s,.009,0,.117,.237,0x6c7175);
      for(const side of [-1,1])place(s,.014,side*.075,.026,.026,0x9d7651);
    }
  }
  const mesh=new T.InstancedMesh(
    new T.BoxGeometry(), new T.MeshStandardMaterial({metalness:.58,roughness:.57}),transforms.length
  );
  for(let j=0;j<transforms.length;j++){
    mesh.setMatrixAt(j,transforms[j]!);
    mesh.setColorAt(j,colors[j]!);
  }
  mesh.visible=false;
  return mesh;
}

export function coaming(root:T.Group){
  const rims=[edge(left),edge(right),edge(stern),edge(bow)];
  root.add(...rims);
  function height(i:number,h:number){
    const rim=rims[i]!;
    rim.visible=h<2.52;
    rim.position.y=h;
  }
  return (l:number,r:number,aft:number,b:number)=>{
    height(0,l);
    height(1,r);
    height(2,aft);
    // The bow begins to taper inboard above the sill.
    height(3,b<1.08?b:3.44);
  };
}
