import { trousers } from "./trousers";
import styles from "./styles.json";
import tones from "./tones.json";
import * as T from "three";
import { texture } from "#graphics";

// A single skinned draw call. Face fill is neutral so dark complexions
// stay legible in the warm, low-key cabin without bleaching the uniform.
function atlas(cloth: T.Material, url: string) {
  const pending = new T.DataTexture(new Uint8Array([128, 128, 128, 255]), 1, 1);
  pending.needsUpdate = true;
  const binding: { value: T.Texture } = { value: pending };
  if (typeof Image !== "undefined") {
    const image = new Image();
    image.onload = () => {
      const map = new T.Texture(image);
      map.flipY = false;
      map.wrapS = map.wrapT = T.RepeatWrapping;
      map.anisotropy = 2;
      map.needsUpdate = true;
      binding.value = map;
      pending.dispose();
    };
    cloth.addEventListener("dispose", () => {
      image.onload = null;
      binding.value.dispose();
    });
    image.src = url;
  }
  return binding;
}
export function uniform(providerMarks: T.Texture) {
  const weave = texture(128, 128, (c) => {
    const pixels = c.createImageData(128, 128);
    for (let y = 0; y < 128; y++)
      for (let x = 0; x < 128; x++) {
        const thread =
          0.62 * Math.sin(((x + y) * Math.PI) / 2) + 0.38 * Math.cos(((x - y) * Math.PI) / 4);
        const v = 235 + 7 * Math.sin(408.13 * x + 311.81 * y) + 10 * thread;
        const i = (y * 128 + x) * 4;
        pixels.data[i] = pixels.data[i + 1] = pixels.data[i + 2] = v;
        pixels.data[i + 3] = 255;
      }
    c.putImageData(pixels, 0, 0);
  });
  weave.wrapS = weave.wrapT = T.RepeatWrapping;
  const cloth = new T.MeshStandardMaterial({
    map: weave,
    vertexColors: true,
    roughness: 0.69,
    metalness: 0.024,
    alphaToCoverage: true,
  });
  // A neutral substitute while the local material atlas decodes. The same
  // texture is shared by the entire cast. There is no on-device face analysis.
  const pigment = atlas(cloth, tones.atlas),
    complexion = atlas(cloth, styles.face),
    strands = atlas(cloth, styles.hair),
    optics = atlas(cloth, styles.eye),
    twill = atlas(cloth, styles.cloth);
  cloth.onBeforeCompile = (program) => {
    Object.assign(program.uniforms, {
      pigment, complexion, strands, optics, twill, providerMarks: { value: providerMarks },
    });
    program.vertexShader =
      "attribute float surface; varying float part; varying vec3 jointPos; varying vec2 finish;\n" +
      program.vertexShader.replace(
        "#include <begin_vertex>",
        "#include <begin_vertex>\npart=surface; jointPos=position; finish=uv;",
      );
    program.fragmentShader =
      "varying float part; varying vec3 jointPos; varying vec2 finish;\n" +
      surfaceShader(program.fragmentShader)
        .replace(
          "#include <map_fragment>",
          `
if(part<11.5) {
#include <map_fragment>
}
`,
        )
        .replace(
          "#include <roughnessmap_fragment>",
          `#include <roughnessmap_fragment>
          if(part>.5 && part<1.5) roughnessFactor=.57;
          if(part>1.5 && part<2.5) roughnessFactor=.23;
          if(part>3.5 && part<4.5) roughnessFactor=.35;
          if(part>7.5 && part<11.5) roughnessFactor=.66;
          `,
        )
        .replace(
          "#include <normal_fragment_maps>",
          `
#include <normal_fragment_maps>
if(part>5.5&&part<6.48)normal=normalize(normal+vec3(textileNormal*.32,0.));
`,
        )
        .replace(
          "#include <opaque_fragment>",
          `
      vec3 E=normalize(vViewPosition);
      float facing=max(dot(normal,E),0.);
      float edge=pow(1.-facing,2.7);
      vec3 albedo=diffuseColor.rgb;
      float sideKey=clamp(.48+.52*dot(normal,normalize(vec3(.52,.63,.47))),0.,1.);
      float reflected=pow(max(0.,dot(reflect(-E,normal),normalize(vec3(.51,.79,.59)))),14.);
      if(part<.5){
        outgoingLight=.69*outgoingLight+albedo*vec3(.218,.294,.406)+vec3(.014,.019,.026)*edge;
      }else if(part<1.5){
        float bounce=smoothstep(-.117,.008,jointPos.y)*(1.-smoothstep(.35,.47,jointPos.y)*.64);
        float underChin=1.-.28*smoothstep(.068,.128,-jointPos.y);
        vec3 diffuseFill=vec3(.56,.548,.555)*(.29+.81*sideKey)*(.57+.43*bounce);
        outgoingLight=(outgoingLight*.67+albedo*diffuseFill)*underChin;
        outgoingLight+=vec3(.047,.035,.031)*reflected+vec3(.057,.029,.021)*edge;
      }else if(part<2.5){
        float lid=smoothstep(.0005,.0059,jointPos.y);
        float fringe=smoothstep(.67,1.38,length((finish-.5)*vec2(1.04,1.77)));
        outgoingLight=(.31*outgoingLight+albedo*vec3(.48,.485,.492))*(1.-.54*lid-.34*fringe);
        outgoingLight+=vec3(.113,.111,.108)*reflected;
      }else if(part<3.5){
        float locks=weave(finish.x*79.+sin(7.*finish.y+finish.x*10.)*2.2)+.42*weave(finish.x*253.+finish.y*9.);
        outgoingLight=(.578*outgoingLight+albedo*vec3(.343,.43,.59))*(1.+.218*locks);
        outgoingLight+=vec3(.039,.029,.025)*reflected+vec3(.039,.041,.048)*edge;
      }else if(part<4.5){
        outgoingLight=albedo*.146+outgoingLight*.754+vec3(.137,.102,.07)*reflected+vec3(.049,.042,.038)*edge;
      }else if(part<5.5){
        outgoingLight=albedo*1.36;
      } else if(part>11.5){
        outgoingLight=outgoingLight*.77+albedo*vec3(.182,.189,.218)+.241*reflected+.063*edge;
      } else if(part>7.5) {
        vec3 p=jointPos;
        float a=atan(p.z,p.x-.02);
        float u=a*.076;
        float v=p.y;
        float curve=sin(v*71.+u*59.)*.003+cos(v*147.+u*16.)*.00076;
        float root=u+curve+.00043*sin(245.*v+246.*u);
        float fibers=.41*weave(root*2298.)+.34*weave(root*4721.-v*175.)+.26*weave(root*8115.+v*396.);
        float grade=1.-smoothstep(.42,1.63,fwidth(root)*692.);
        float w=fract(sin(dot(floor(vec2(root*1224.,v*138.)),vec2(43.821,172.118)))*42315.32)-.5;
        float shafts=.17*weave(root*478.)+.092*weave(root*945.+27.*v);
        float detail=pow(max(0.,1.-facing),2.);
        float key=.936+.44*shafts+.19*fibers+.286*w*grade;
        float sheen=pow(max(0.,dot(normal,normalize(vec3(.12,.96,.29)))),4.);
        outgoingLight=(.69*outgoingLight+albedo*vec3(.40,.411,.438))*key;
        outgoingLight+=vec3(.013,.012,.011)*detail+vec3(.029,.022,.017)*reflected;
        outgoingLight+=vec3(.016,.014,.012)*sheen*(.86+.14*fibers);
        if(part>10.5){
          // The textured curly hair uses crossing cards. Give them a common
          // local light frame so the edges do not become a checkerboard.
          vec3 shade=normalize(p-vec3(.007,.027,0.));
          float rimLight=dot(shade,normalize(vec3(.778,.9,.324)));
          float coils=weave(p.y*739.+4.58*sin(518.*p.z+418.*p.x))*.149+weave(p.x*579.+4.1*sin(508.*p.y+232.*p.z))*.148;
          outgoingLight=albedo*vec3(.83,.80,.738)*(.73+.461*rimLight+coils)+vec3(.014,.011,.009)*(1.+rimLight);
        }
      } else if(part>6.48){
         outgoingLight=.465*outgoingLight+albedo*vec3(.48,.55,.67)*(.73+.32*sideKey);
      }else{
         outgoingLight=.645*outgoingLight+albedo*vec3(.21,.29,.41)+.012*edge;
      }
      #include <opaque_fragment>
      if(part>7.5)gl_FragColor.a=fiberAlpha;
      `,
        );
  };
  return cloth;
}

// Garment masks use the unposed mesh. Pattern edges stay put on bent
// sleeves, and fwidth fades the threads away when the camera moves out.
function surfaceShader(source: string) {
  return (
    `
uniform sampler2D pigment,complexion,strands,optics,twill,providerMarks;
float band(float s, float width) {
  float blur=max(.00054,fwidth(s)*.78);
  return 1.-smoothstep(max(0.,width-blur),width+blur,abs(s));
}
float weave(float x) {
 float fade=1.-smoothstep(1.5,4.,fwidth(x));
 return fade*sin(x);
}
` +
    source.replace(
      "#include <color_fragment>",
      `
#include <color_fragment>
float fiberAlpha=1.;
vec2 textileNormal=vec2(0.);
if(part>.5&&part<1.5&&jointPos.y<.171){
 vec3 p=jointPos;
 vec2 uv=vec2(p.z*.95+p.x*.34,p.y+p.x*.137);
 vec2 uvSkin=vec2(.5-p.z/.16,(.065-p.y)/.192);
 float id=floor(finish.x+.001);
 vec2 tile=vec2(mod(id,10.),floor(id*.1));
 vec2 uvAtlas=(tile+clamp(uvSkin,vec2(.012),vec2(.988)))*.1;
 vec3 layer=texture2D(pigment,uvAtlas).rgb-.502;
 float mask=smoothstep(.021,.068,p.x)*smoothstep(-.127,-.102,p.y)*(1.-smoothstep(.04,.061,p.y));
 float d;
 vec3 iq=floor(p*1086.+finish.x);
 float tint=fract(sin(dot(iq,vec3(31.122,78.287,197.564)))*4267.34);
 d=1.-smoothstep(.49,1.79,max(length(dFdx(p*870.)),length(dFdy(p*870.))));
 vec3 skin=diffuseColor.rgb;
 vec2 pore=uv*366.;
 float seed=fract(sin(dot(floor(pore),vec2(56.133,35.27)))*5165.151);
 vec2 shift=vec2(fract(seed*17.36),fract(seed*8.19));
 float grain=1.-smoothstep(.014,.22,length(fract(pore)-.13-.74*shift));
 float cheeks=exp(-length(vec2((abs(p.z)-.038)*32.,(p.y+.028)*57.)));
 float sun=step(.5,mod(finish.y,2.));
 skin*=1.+(tint-.49)*.086*d;
 skin*=1.-grain*seed*cheeks*(.075+.66*sun)*smoothstep(.25,.97,seed)*d;
 float older=step(1.,mod(floor(finish.y*.5),2.));
 float whiskers=step(1.,mod(floor(finish.y*.25),2.));
 float full=step(8.,mod(finish.y,16.));
 float cheekEdge=-.088+.052*smoothstep(.022,.076,abs(p.z));
 float jaw=(1.-smoothstep(cheekEdge-.021,cheekEdge+.017,p.y))*smoothstep(-.026,.053,p.x)
     *(1.-smoothstep(.099,.129,-p.y));
 float upper=1.-smoothstep(.61,1.21,length(vec2(p.z/.032,(p.y+.055+.017*smoothstep(.002,.033,abs(p.z)))/.008)));
 float moustache=upper*smoothstep(.08,.112,p.x)*(1.-.46*(1.-smoothstep(.001,.005,abs(p.z))));
 float beard=whiskers*max(jaw,moustache);
 vec2 stubble=vec2((p.z-p.x*sign(p.z)*.39)+p.y*.071,p.y-.12*abs(p.z));
 stubble.x+=.0019*sin(107.*p.y+72.*abs(p.z))+.001*cos(93.*p.y);
 float curl=.43*weave(stubble.x*1938.)+.39*weave(stubble.x*2635.+p.y*223.)+.39*weave(stubble.x*3687.+p.y*479.);
 float strand=.94+.13*curl+.42*(tint-.5)*d;
 float salt=older*(.491+.098*curl+.184*(tint-.5)*d);
 vec3 beardTone=mix(skin*.23+vec3(.012,.009,.007),vec3(.27,.235,.19),salt);
 vec3 whisker=mix(skin*.55+beardTone*.48,beardTone,full)*max(.35,strand);
 skin=mix(skin,whisker,beard*(.48+.37*full));
 float creases=band(p.y-.033-.002*sin(p.z*96.),.00038)+band(p.y-.04-.003*sin(p.z*83.),.00055);
 skin*=1.-.14*older*creases*smoothstep(.056,.114,p.x);
 float socket=(abs(p.z)-.032)*72.;
 float lash=.0045-.0058*socket*socket+.0012*socket;
 float liner=band(p.y-lash,.00075)*(1.-smoothstep(.86,1.12,abs(socket)))*smoothstep(.062,.092,p.x);
 skin*=1.-.51*liner;
 skin*=mix(vec3(1.),clamp(vec3(1.)+(1.78+.43*older)*layer,vec3(.29),vec3(1.54)),mask);
 // The Studio head supplies the actual eyelids, nostrils and mouth.
 // Restrict the local CC0 skin sample to adjacent facial tissue.
 float female=step(16.,finish.y);
 vec2 cell=vec2(1.-female,older);
 vec2 uvHead=vec2(.5-p.z/.17,(.067-p.y*.956)/.19);
 vec3 relief=texture2D(complexion,.5*(cell+clamp(uvHead,vec2(.006),vec2(.994)))).rgb-.502;
 float nose=smoothstep(.085,.113,p.x);
 float orbital=length(vec2((abs(p.z)-.0325)/.016,(p.y+.001)/.0064));
 float clearEye=smoothstep(.89,1.46,orbital);
 float fade=clearEye*smoothstep(.023,.067,p.x)*(1.-smoothstep(.062,.08,abs(p.z)))*(1.-smoothstep(.04,.067,p.y))*smoothstep(-.115,-.091,p.y);
 float lip=length(vec2(p.z/.023,(p.y+.071-.004*female)/.008));
 fade*=.46+.54*smoothstep(.92,1.69,lip);
 skin*=mix(vec3(1.),clamp(vec3(1.)+1.85*relief,vec3(.48),vec3(1.46)),fade);
 // Lid hollow, lower lid and nasolabial plane in physical face coordinates.
 float orbitShade=exp(-length(vec2((abs(p.z)-.034)/.021,(p.y+.007)/.008)));
 float smileLine=(abs(p.z)-.014)+.39*(p.y+.039);
 float cheeksFade=smoothstep(.078,.108,p.x)*(1.-smoothstep(.013,.037,abs(p.y+.062)));
 skin*=1.-.22*orbitShade*smoothstep(.061,.092,p.x);
 skin*=1.-(.067+.096*older)*band(smileLine,.0017)*cheeksFade;
 skin*=1.-.11*nose*exp(-abs(p.y+.045)*235.);
 skin*=1.-.176*exp(-abs(p.y-.008)*78.)*(1.-smoothstep(.016,.031,abs(abs(p.z)-.0325)))*smoothstep(.041,.097,p.x);
 float lowerLip=length(vec2(p.z/.019,(p.y+.076-.005*female)/.0031));
 skin+=vec3(.063,.038,.025)*max(0.,1.-lowerLip)*nose;
 float mouthLine=length(vec2(p.z/.023,(p.y+.0715-.004*female-.003*smoothstep(.0,.023,abs(p.z)))/.00126));
 skin*=1.-.28*(1.-smoothstep(.2,1.33,mouthLine))*nose;
 diffuseColor.rgb=skin;
}
if(part>1.5 && part<2.5){
 vec3 iris=texture2D(optics,clamp(finish,vec2(.003),vec2(.997))).rgb;
 float rad=length(finish-.5);
 float irisMask=1.-smoothstep(.396,.523,rad);
 float rim=smoothstep(.351,.447,rad)*(1.-smoothstep(.447,.535,rad));
 diffuseColor.rgb*=mix(vec3(1.),.38+iris*1.02,irisMask)*(1.-.38*rim);
}
if(part>7.5&&part<11.5){
 vec2 strand=texture2D(strands,finish).rg;
 float density=strand.r;
 float limit=part>10.5?.004:part>9.5?.172:part>8.5?.54:.195;
 if(density<limit || (part>8.5&&part<9.5&&jointPos.y<-.0015))discard;
 fiberAlpha=smoothstep(limit,limit+(part>10.5?.074:.264),density);
 float fiber=pow(max(strand.g,.084)*2.,1.51);
 diffuseColor.rgb*=part>10.5?(.83+.177*fiber):fiber*(.63+.46*density);
}
if(part>6.48&&part<7.5) {
 // Dorsal pads, nail beds and crease lines in the bind hand's coordinates.
 // Each detail moves with all four interpolated finger weights.
 vec3 p=jointPos;
 float x=p.x,h=p.y,s=abs(p.z);
 float female=mod(floor(finish.x+.01),2.);
 vec2 pad=x>.0195?mix(vec2(.032,.911),vec2(.028,.869),female)
    :x>-.001?mix(vec2(.011,.917),vec2(.007,.883),female)
    :x>-.023?mix(vec2(-.009,.91),vec2(-.013,.873),female)
    :mix(vec2(-.028,.889),vec2(-.033,.858),female);
 float dorsal=smoothstep(.458,.467,h);
 float nail=1.-smoothstep(.69,1.,length((vec2(x,s)-pad)/vec2(.0053,.0078)));
 float finger=smoothstep(.806,.84,s+.021*female);
 float skinFold=band(s-pad.y+.019,.0011)+band(s-pad.y+.042,.00147);
 vec3 skin=diffuseColor.rgb;
 skin*=1.-.26*skinFold*finger;
 skin*=1.+finger*.111;
 skin*=1.-.12*band(h-.437,.0031);
 skin=mix(skin,skin*.84+vec3(.163,.081,.066),dorsal*nail);
 diffuseColor.rgb=skin;
}
if(part>5.5 && part<=6.48){
 vec3 p=jointPos;
 float x=p.x,y=p.y,z=p.z,a=abs(z);
 float tier=mod(floor((finish.y+.01)/16.),4.);
 float styleCode=mod(finish.y,16.);
 float k=floor((styleCode+.01)/4.);
 float variant=mod(styleCode,4.);
 float women=mod(floor(finish.x+.01),2.);
 float front=smoothstep(.021,.063,x);
 float arm=smoothstep(.141,.207,a)*smoothstep(.345,.404,y);
 float torso=smoothstep(.062,.099,y)*(1.-arm);
 float jacket=step(.079,y);
 float leg=1.-jacket;
 float grain=weave((x+z)*1820.+y*422.)*weave(y*1727.-z*330.);
 float fold=weave(y*204.+sin(z*25.)*3.+x*19.);
 vec3 shell=diffuseColor.rgb;
 if(k<.5&&women>.5&&variant>1.5)shell=mix(shell,vec3(.049,.039,.099),.613);
 vec3 web=vec3(.017,.025,.035);
 vec3 tan=k<.5?vec3(.054,.073,.086):k<1.5?vec3(.116,.053,.027):k<2.5?vec3(.078,.068,.037):vec3(.092,.038,.026);
 vec3 trim=k<.5?vec3(.48,.29,.115):k<1.5?vec3(.67,.407,.155):k<2.5?vec3(.371,.422,.222):vec3(.348,.204,.101);
 trim=tier<.5?mix(trim,vec3(.34,.38,.43),.78):tier<1.5?vec3(.76,.80,.85):tier<2.5?vec3(.84,.65,.34):vec3(.95,.79,.42);
 // Rib panels, shoulder yoke and a stitched seam across the shoulder.
 float edge=.411+.024*smoothstep(.055,.162,a)-.017*smoothstep(.0,.055,a);
 if(k>2.5)edge-=.035;
 float shoulder=smoothstep(edge-.001,edge+.001,y);
 vec3 cloth=mix(shell,shell*.48+vec3(.001,.006,.012),shoulder*torso);
 cloth=mix(cloth,shell*.41+.49*tan,arm*(k<.5?.12:.74));
 // Reinforced shoulder panels curve toward the chest zip.
 float shellEdge=.098+.037*smoothstep(.173,.399,y)-.032*women+.018*variant*.28;
 float yoke=smoothstep(.309,.335,y+.41*a)*jacket;
 float lapel=smoothstep(.024,.062,a)*smoothstep(-.016,.032,x);
 vec3 canvas=k<.5?mix(vec3(.388,.419,.459),vec3(.496,.555,.607),women):k<1.5?vec3(.484,.185,.069):k<2.5?vec3(.268,.246,.156):vec3(.25,.227,.282);
 float panel=smoothstep(-.004,.004,shellEdge-a)*torso;
 cloth=mix(cloth,mix(shell*1.65,canvas,.85),panel*(1.-yoke*.88)*smoothstep(.092,.102,y));
 cloth=mix(cloth,canvas*mix(.79,1.06,lapel),(.42+.38*women)*yoke*(1.-arm));
 if(tier>2.5)cloth=mix(cloth,vec3(.035,.052,.082),.48*yoke*(1.-arm));
 cloth=mix(cloth,.074*shell+.84*web,torso*band(y+.41*a-.326,.009));
 cloth=mix(cloth,trim,torso*(band(y+.41*a-.327,tier>2.5?.003:.0021)+(tier>2.5?band(y+.41*a-.318,.0026):0.)));
 cloth*=1.-.19*torso*band(abs(z)-shellEdge,.004);
 float side=abs(z)-(.088+.012*weave((y-.26)*13.)-.016*women);
 cloth=mix(cloth,web+.19*shell,torso*smoothstep(.0,.007,side)*.77);
 cloth=mix(cloth,trim,.59*torso*band(y-edge,.0026));
 cloth*=1.-.35*band(y-edge-.005,.0019)*torso;
 cloth=mix(cloth,canvas*.863,arm*band(a-.27,.083));
 float seam=band(side-.005,.00135)+band(side+.003,.00091);
 cloth+=seam*torso*vec3(.032,.028,.021);
 float zip=z-(variant>2.5?.019:.0);
 float hem=torso*front;
 cloth=mix(cloth,web*.85,hem*band(zip,.0085));
 cloth=mix(cloth,trim*(tier>2.5?1.1:.57+.21*weave(y*510.)),hem*band(zip,tier>2.5?.0036:.002));
 cloth*=1.-.34*band(abs(zip)-.011,.0016)*hem;
 // Back of the shoulder and sleeve have a different fabric density.
 float cuff=a-(women>.5?.15:.183);
 cloth=mix(cloth,shell*1.16+vec3(.005,.006,.008),arm*band(cuff-.213,.108));
 cloth=mix(cloth,tan,arm*band(cuff-.417,.047));
 float bicep=tier<.5?0.:tier<1.5?band(cuff-.172,.005):tier<2.5?max(band(cuff-.162,.0042),band(cuff-.18,.0042)):max(band(cuff-.178,.0065),max(band(cuff-.158,.0038),band(cuff-.198,.0038)));
 cloth=mix(cloth,trim,arm*bicep);
 cloth*=1.-arm*.3*band(cuff-.278,.005);
 // Quilted leather harness on utility and expedition uniforms.
 if(k>.5){
   float belt=k>1.5&&k<2.5?abs(z+.119-.53*(y-.14))-.012:a-.052-.058*smoothstep(.345,.52,y);
   float strap=torso*smoothstep(.092,.097,y);
   cloth=mix(cloth,tan*(.93+.063*weave(belt*1550.)),band(belt,.016)*strap);
   cloth=mix(cloth,web*.73,band(abs(belt)-.016,.002)*strap);
   cloth+=vec3(.098,.062,.038)*band(abs(belt)-.012,.00082)*strap*(.52+.4*weave(y*750.));
   float buckle=max(abs(belt)-.023,abs(y-.245)-.016);
   cloth=mix(cloth,trim*.67,band(buckle,.0036)*strap);
   cloth=mix(cloth,tan*.77,band(belt,.018)*band(y-.243,.008)*strap);
 }
 ${trousers}
 float badge=max(abs(z+.066)-.034,abs(y-.371)-.015), slatMask=tier<.5?band(y-.372,.002):tier<1.5?max(band(y-.368,.0022),band(y-.376,.0022)):max(band(y-.366,.0021),max(band(y-.372,.0021),band(y-.378,.0021)));
 cloth=mix(cloth,web*(1.2+.22*weave(y*961.)),(1.-smoothstep(.0,.002,badge))*hem);
 cloth=mix(cloth,trim*(tier>2.5?1.12:tier>1.5?1.0:.72),max(band(badge,.0018),tier>2.5?band(badge-.004,.0014):0.)*hem);
 cloth+=(tier<.5?vec3(.10,.15,.18):tier<1.5?vec3(.20,.38,.44):tier<2.5?vec3(.28,.34,.22):vec3(.56,.44,.16))*slatMask*band(z+.067,.026)*hem*(.7+.35*weave(z*511.));
 if(tier>.5){
  float sh=max(abs(z-.065)-.028,abs(y-.366)-(tier>2.5?.021:.016)), cv=y-.363+.007*cos((z-.065)*125.);
  float chev=tier<1.5?band(cv,.0022):tier<2.5?max(band(cv-.0045,.002),band(cv+.0045,.002)):max(band(cv-.0065,.002),max(band(cv,.002),band(cv+.0065,.002)));
  cloth=mix(mix(cloth,vec3(.024,.036,.056),(1.-smoothstep(.0,.002,sh))*hem),trim,band(sh,tier>2.5?.0024:.0016)*hem);
  cloth=mix(cloth,trim*(tier>2.5?1.15:1.),hem*band(z-.065,.021)*chev);
  if(tier>2.5)cloth+=vec3(.45,.34,.12)*hem*(1.-smoothstep(.0025,.0055,abs(y-.377)+abs(z-.065)));
 }
 // Warm contact tones at elbows, collar, belt and articulated knee.
 float wrinkle=band(y-.147,.071)*torso*.079+leg*band(y+.417,.051)*.093;
 float pat=weave((x+z)*811.+y*76.)*.5+weave(z*279.+y*614.)*.47;
 cloth*=1.+grain*.113+fold*wrinkle+pat*.092;
 float piping=max(abs(y-.329)-.028,abs(z-.071)-.031);
 cloth*=1.-.27*band(piping,.0019)*hem;
 cloth+=vec3(.07,.063,.039)*band(piping-.004,.001)*hem;
 cloth+=vec3(.053,.045,.038)*band(y+.61,.004)*leg;
 cloth*=1.-.576*band(y+.893,.0041)*leg;
 cloth*=1.+arm*weave(a*142.+x*41.)*.117*band(cuff-.309,.084);
 cloth*=1.-.31*band(y-.09,.039)-.3*band(y-.54,.037)*(1.-arm);
 float reinforced=band(y+.421,.076)*leg*front;
 cloth=mix(cloth,web+.143*shell,reinforced*smoothstep(.033,.067,a));
 // Reinforced inset hem where the work trouser meets the boot.
 cloth=mix(cloth,web*.75,band(y+.61,.012));
 cloth+=vec3(.053,.04,.026)*band(abs(y+.61)-.009,.0014);
 cloth*=1.-.46*smoothstep(.9,.927,-y);
 vec2 grainUV=vec2(z*1.69+x*.82,y*1.95+.64*x);
 grainUV.y+=.016*sin(99.*y+z*13.)*band(y-.177,.089);
 vec3 textile=texture2D(twill,grainUV).rgb-.502;
 textileNormal=textile.gb;
 float emboss=textile.r*1.46+.46*textile.g-.16*textile.b;
 cloth*=max(.51,1.+emboss);
 // Cloth pressure and soft folds near belt, elbows, seat and knees.
 float beltFold=sin(134.*y+cos(z*44.)+x*48.)*band(y-.16,.07)*torso;
 float limbFold=sin(151.*a+sin(x*33.)+y*29.)*band(cuff-.319,.071)*arm;
 cloth*=1.+.135*beltFold+.166*limbFold;
 cloth*=1.-.15*band(y-.107,.009)-.29*torso*band(y-.491,.041)*(1.-smoothstep(.0,.068,a));
 cloth=mix(cloth,shell*.31,(1.-smoothstep(.078,.115,a))*smoothstep(.464,.507,y));
 // The sign is sampled on the back of the bind-pose jacket. Its UVs
 // remain on the deforming cloth through turning, sitting and reaching.
 float mark=floor((finish.y+.01)/64.)-1.;
 if(mark>=0. && x<-.02 && abs(y-.307)<.06575 && a<.06575){
   vec2 uvMark=vec2(z,.307-y)/.1315+.5;
   vec2 tile=vec2(mod(mark,4.),floor(mark*.25));
   vec4 patchInk=texture2D(providerMarks,(tile+clamp(uvMark,vec2(.025),vec2(.975)))*.25);
   float backing=1.-smoothstep(-.063,-.023,x);
   cloth=mix(cloth,patchInk.rgb*(1.+.27*emboss),patchInk.a*backing);
 }
 diffuseColor.rgb=cloth;
}
`,
    )
  );
}
