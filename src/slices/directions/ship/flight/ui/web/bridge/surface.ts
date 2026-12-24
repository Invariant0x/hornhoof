import * as T from "three";
import { finishFragment, finishVertex } from "./hull/finish";

// Atlas UVs hold the path-traced lighting. Normal, roughness and paint wear
// are a second texture in metres. The camera controls neither set of UVs.
export function surface(
  local: T.Matrix4,
  atlas: T.Texture,
  patina: T.Texture,
  finishes: T.Texture,
  plates: T.Texture,
  reflection?: { texture: T.Texture; basis: T.Matrix3 },
  placements?: T.DataTexture,
) {
  atlas.updateMatrix();
  return new T.ShaderMaterial({
    side: T.DoubleSide,
    vertexColors: true,
    alphaToCoverage: true,
    defines: placements ? { HAS_FURNITURE: 1 } : {},
    uniforms: {
      cutaway: { value: 1 },
      sight: { value: Array.from({ length: 28 }, () => new T.Vector2(-0.45, 0.89)) },
      exposure: { value: 1 },
      sectionId: { value: -1 },
      sectionHeight: { value: 0 },
      toDeck: { value: local.clone() },
      fromDeck: { value: local.clone().invert() },
      poses: { value: Array.from({ length: 28 }, () => new T.Vector4(1, 0, 0, 0)) },
      doors: { value: Array.from({ length: 112 }, () => new T.Vector4(0, 0, 0, 0)) },
      moving: { value: Array.from({ length: 28 }, () => 0) },
      uvMatrix: { value: atlas.matrix.clone() },
      atlas: { value: atlas },
      patina: { value: patina },
      finishes: { value: finishes },
      plates: { value: plates },
      skyMetal: { value: reflection?.texture ?? null },
      skyBasis: { value: reflection?.basis ?? new T.Matrix3() },
      placements: { value: placements ?? null },
    },
    vertexShader: `
      uniform highp sampler2D placements;
      uniform mat4 toDeck,fromDeck;
      uniform float cutaway;
      uniform vec2 sight[28];
      uniform vec4 poses[28],doors[112];
      uniform float moving[28];
      uniform mat3 uvMatrix;
      varying vec3 p,normalAtPoint,facing,eye;
      varying vec2 atlasUV;
      varying vec2 deckPoint;
      varying float kind,owner;
      flat varying float relocated, cutHeight;
      flat varying vec4 port0,port1,port2,port3;
      ${finishVertex}
      void main(){
        owner=floor(color.r*255.+.5);
        float code=floor(color.b*255.+.5);
        float section=floor(code/16.);
        kind=mod(code,16.);
        atlasUV=(uvMatrix*vec3(uv,1.)).xy;
        p=(toDeck*vec4(position,1.)).xyz;
        normalAtPoint=normalize(mat3(toDeck)*normal);
        deckPoint=p.xz;
        mat2 item=mat2(1.);
        #if defined(USE_COLOR_ALPHA) && defined(HAS_FURNITURE)
          int furniture=int(floor(color.a*255.+.5));
          if(furniture>0&&furniture<64){
            vec4 dst=texelFetch(placements,ivec2(furniture,0),0);
            if(dst.x>.5){
              owner=dst.x;
              vec2 axis=dst.y<.5?vec2(1.,0.):dst.y<1.5?vec2(0.,1.):dst.y<2.5?vec2(-1.,0.):vec2(0.,-1.);
              item=mat2(axis.x,-axis.y,axis.y,axis.x);
              deckPoint=item*p.xz+dst.zw;
            }
          }
        #endif
        int id=int(owner);
        vec4 u=poses[id];
        relocated=moving[id];
        port0=doors[4*id];port1=doors[4*id+1];
        port2=doors[4*id+2];port3=doors[4*id+3];
        mat2 turn=mat2(u.x,-u.y,u.y,u.x);
        vec3 oriented=normal;
        oriented.xz=turn*item*oriented.xz;
        facing=normalize(normalMatrix*oriented);
        vec4 world=vec4(p,1.);
        world.xz=turn*deckPoint+u.zw;
        // The high band carries each wall's local outward direction.
        // Keep the low rail, floor, furniture and hatches fixed. The cut
        // moves continuously as the camera crosses a wall's tangent.
        cutHeight=100.;
        if(section>14.5){
          world.y+=cutaway*.83;
          if(cutaway>.92)cutHeight=-5.;
        }else if(section>.5){
          float a=(section-1.)*.7853981633974483;
          vec2 outward=turn*vec2(cos(a),-sin(a));
          float side=dot(outward,sight[id]);
          cutHeight=mix(2.945,.04,cutaway*smoothstep(-.095,.225,side));
        }
        vec4 mv=modelViewMatrix*fromDeck*world;
        eye=-mv.xyz;
        coat=floor(uv1.x*8.);
        orientation=item*u.xy;
        form=vec2(uv1.x*8.-coat,uv1.y);
        toObserver=transpose(normalMatrix)*eye;
        toObserver.xz=transpose(turn*item)*toObserver.xz;
        gl_Position=projectionMatrix*mv;
      }
    `,
    fragmentShader: `
      uniform sampler2D atlas,patina,finishes;
      uniform float sectionId, sectionHeight;
      uniform float exposure;
      varying vec3 p,normalAtPoint,facing,eye;
      varying vec2 atlasUV;
      varying vec2 deckPoint;
      varying float kind,owner;
      flat varying float relocated, cutHeight;
      flat varying vec4 port0,port1,port2,port3;

      ${finishFragment}
      bool aperture(vec4 rect){
        vec2 d=abs(deckPoint-rect.xy);
        if(d.x>=rect.z||d.y>=rect.w)return false;
        // The port-side entrance of 01 has three raised 77 mm plates.
        // Keep them behind the 360 mm overlap of the passage tread.
        return !(owner==1.&&rect.y<0.&&deckPoint.y-rect.y>.36&&p.y<.080);
      }
      float lightPatch(vec3 pos,vec3 point,float spread){
        vec3 d=(pos-point)/spread;
        return exp(-dot(d,d));
      }
      void main(){

        if(p.y>cutHeight)discard;
        if(abs(owner-sectionId)<.5&&p.y>sectionHeight)discard;
        // Preserve the 42 mm deck trim and 60.5 mm service threshold,
        // both below the 71 mm passage tread. Cutting into either reveals
        // unlit faces beneath the plates.
        float coverage=1.;
        float aa=clamp(.62*fwidth(p.y),.0001,.015);
        if(p.y>.064&&p.y<2.184+aa&&(aperture(port0)||aperture(port1)||aperture(port2)||aperture(port3))){
          coverage=smoothstep(2.184-aa,2.184+aa,p.y);
          if(coverage<=0.)discard;
        }
        if(relocated>.5){
          // Integral elbows belong to the fixed sample. Free ports end at
          // the cabin wall. Standalone engines are mounted at the actual aft.
          if(owner==1.&&deckPoint.x< -1.957)discard;
          if(owner==13.&&deckPoint.x<2.489)discard;
          if(owner==17.&&deckPoint.x>-.551)discard;
          if((owner==9.||owner==18.||owner==19.)&&deckPoint.x<-30.671)discard;
          if(owner==10.&&deckPoint.x<-9.067)discard;
          if(owner==3.&&deckPoint.x<-22.122)discard;
        }
        vec3 n=normalize(normalAtPoint);
        vec3 w=pow(abs(n),vec3(8.));
        w/=max(.0001,w.x+w.y+w.z);
        vec3 st=p/1.10;
        vec4 a=texture2D(patina,st.zy);
        vec4 b=texture2D(patina,st.xz);
        vec4 d=texture2D(patina,st.xy);
        vec4 details=a*w.x+b*w.y+d*w.z;
        vec2 ax=a.rg*2.-1., ay=b.rg*2.-1., az=d.rg*2.-1.;
        vec3 slope=w.x*vec3(0.,ax.y,ax.x)+w.y*vec3(ay.x,0.,ay.y)+w.z*vec3(az.x,az.y,0.);
        float sheet=kind<3.5||(kind>8.5&&kind<9.5)?1.:.0;
        float paint=1.-step(.49,abs(kind-9.));
        float organic=1.-step(.49,abs(kind-5.));
        float weave=1.-step(.49,abs(kind-4.));
        float glass=1.-step(.49,abs(kind-7.));
        float lamp=1.-step(.49,abs(kind-6.));
        vec3 litNormal=normalize(n+(.31+sheet*.95)*slope);
        vec3 sun=normalize(vec3(-.614,.57,.68));
        float relief=dot(litNormal-n,sun);
        float wear=details.a-.5;
        float rough=details.b;
        vec3 c=texture2D(atlas,atlasUV).rgb;
        float rim=pow(1.-min(1.,abs(dot(normalize(facing),normalize(eye)))),3.);
        float brightness=dot(c,vec3(.29,.58,.13));
        float shadow=1.-smoothstep(.07,.31,brightness);
        float edge=1.-smoothstep(.84,.996,max(max(abs(n.x),abs(n.y)),abs(n.z)));
        float warm=lightPatch(p,vec3(-5.,.85,3.15),1.62)+lightPatch(p,vec3(.16,1.,-2.73),3.113);
        float cabin=lightPatch(p,vec3(-5.39,1.29,.72),2.)+lightPatch(p,vec3(4.72,1.1,.83),1.08);
        float dock=lightPatch(p,vec3(2.62,.27,5.51),.91);
        float greenhouse=smoothstep(2.36,3.131,p.x)*smoothstep(2.65,3.66,-p.z)*smoothstep(.15,.78,p.y);
        c=pow(c,vec3(1.052));
        c*=vec3(.917,.954,1.034)+vec3(.34,.274,.22)*warm;
        c*=1.-.234*cabin+.35*dock+.052*greenhouse;
        c+=vec3(.00224,.00174,.00152)*shadow;
        c*=1.+.21*weave*wear+.3*organic*wear;
        // Roll off the grow lights on pale leaf tips. Fruit shares this
        // material class, so leave the red end of the spectrum untouched.
        float leaf=organic*(1.-smoothstep(.0,.16,c.r-c.g));
        c*=mix(vec3(1.),vec3(.54,.78,.38),leaf*smoothstep(.12,.83,brightness));
        c+=vec3(.007,.005,.003)*dock;
        c+=vec3(.001,.002,.0004)*greenhouse;
        if(sheet>.5){
          float k=(kind<1.5?.49:.69)+.41*paint;
          float diffuse=max(0.,dot(litNormal,sun));
          float machining=1.-smoothstep(.0025,.016,max(length(dFdx(p)),length(dFdy(p))));
          c*=clamp(1.+k*(wear*1.95+relief*.94),.77,1.25);
          // Light on the rolled sheet follows the bevelled geometry. Keep
          // contrast local to the existing material, including deep panels.
          float mill=slope.y+slope.z*.6;
          c*=clamp(1.+machining*(1.35*mill+1.2*wear+.42*(.606-rough)),.71,1.31);
          c+=vec3(.009,.009,.0098)*machining*max(0.,1.9*mill+.8*wear)*shadow;
          c*=mix(1.,.84,paint);
          // Grazing light catches only the rolled corners of the plates.
          c+=vec3(.012,.011,.009)*diffuse*edge*(.6+wear)*shadow;
          c+=vec3(.007,.006,.005)*(1.-rough)*edge;
          c+=vec3(.003,.003,.004)*rim*shadow;
          // Weak cool fill on shadowed frame and cladding. Preserve black
          // recesses as well as plate faces already lit by the warm rig.
          float darkHull=step(1.5,kind)*(1.-step(3.5,kind))
            *smoothstep(.001,.008,brightness)*(1.-smoothstep(.018,.075,brightness));
          c+=vec3(.0065,.0079,.010)*(.21+.79*diffuse)*darkHull;
        }
        if(kind>9.5&&kind<11.5){
          // Satin steel and glazed pottery have clean, broad reflections.
          vec3 ray=reflect(-normalize(eye),normalize(facing));
          float soft=pow(max(dot(ray,normalize(vec3(.5,.71,.49))),0.),10.);
          float steel=1.-step(10.5,kind);
          c+=vec3(1.,.836,.638)*(soft*(.032+.053*steel)+rim*.018)*smoothstep(.008,.09,brightness);
        }
        c+=vec3(.018,.027,.04)*glass*(.21+.53*rim);
        // Grain is evaluated in metres. Filter the high frequencies at a distance,
        // leaving a stable warm diffuse texture in wide shots.
        float nearView=1.-smoothstep(.003,.032,max(length(dFdx(p)),length(dFdy(p))));
        vec2 grainUV=abs(n.y)>.6?p.xz:abs(n.x)>.6?p.zy:p.xy;
        float timber=1.-step(.49,abs(kind-8.));
        float polished=1.-step(.49,abs(kind-10.));
        float leather=1.-step(.49,abs(kind-12.));
        // Pigment follows the part. A wide plank reveals its grain, yarns
        // resolve at cushion distance and only the metal catches tooling marks.
        vec2 coord=grainUV+vec2(.289,.371)*owner;
        vec2 grainScale=vec2(.59,.87);
        if(weave>.5)grainScale=vec2(1.57);
        if(leather>.5)grainScale=vec2(1.37);
        if(sheet+polished>.5)grainScale=vec2(.72,.88);
        vec4 finish=texture2D(finishes,coord*grainScale)-.5;
        float fibre=dot(finish.rgb, vec3(1.49*timber,.99*weave,.86*leather));
        float mark=finish.a*(1.29*sheet+.66*polished);
        float tactile=clamp(fibre+mark,-.46,.42);
        c*=1.+tactile*nearView;
        c+=nearView*edge*vec3(.004,.003,.002)*(sheet+polished);
        c*=1.+nearView*timber*finish.r*vec3(.04,.12,.21);
        c+=nearView*leather*rim*vec3(.008,.006,.005);
        c+=lamp*vec3(.12,.068,.025)*smoothstep(.092,.35,brightness);
        if(lamp>.5&&p.y>1.44&&p.y<1.81){
          c+=vec3(.52,.32,.127)*smoothstep(.22,.71,brightness);
        }
        if(coat>.5)c=plating(c,n,slope,wear,rough,max(length(dFdx(p)),length(dFdy(p))));
        gl_FragColor=vec4(c*exposure,coverage);
        #include <colorspace_fragment>
      }
    `,
  });
}
