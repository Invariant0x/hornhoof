// Sew the waistband and utility pockets into the skinned cloth. The pattern
// uses metres in the bind pose, so the edges follow each hip through a bend.
export const trousers = /* glsl */ `
 float rise=y-.095+.006*front+.003*weave(37.*z);
 float bandEdge=abs(rise)-.014;
 vec3 webbing=mix(web,tan,.34);
 cloth*=1.-.32*band(bandEdge,.006);
 cloth=mix(cloth,webbing*(.9+.09*weave(z*2250.)),band(rise,.014));
 cloth+=vec3(.085,.062,.043)*band(bandEdge+.003,.00085)*(.67+.32*weave((z+x)*1610.));
 float loop=band(a-.072,.008)*band(rise,.021);
 cloth=mix(cloth,webbing*1.63,loop);
 cloth*=1.-.51*loop*band(abs(rise)-.014,.0016);
 float clasp=max(a-.023,abs(rise)-.012);
 cloth=mix(cloth,web,(1.-smoothstep(-.002,.002,clasp))*front);
 cloth=mix(cloth,trim*.73,front*max(band(clasp,.002),band(z-.005,.0025)*band(rise,.009)));
 // Curved yoke and a pair of shallow folds ease the seat into the inseam.
 float backPanel=leg*(1.-smoothstep(-.058,.004,x));
 float seamY=y-.036-.21*a;
 cloth*=1.-.25*band(seamY,.003)*backPanel;
 cloth+=vec3(.029,.025,.019)*band(seamY-.005,.001)*backPanel;
 cloth*=1.-.19*band(z,.0021)*backPanel*band(y,.055);
 float drape=y+.092-.22*a;
 cloth*=1.+.072*weave(191.*drape+sin(z*39.))*band(drape,.056)*leg;
 // A field suit has two pockets, a minimal suit one, a tailored suit none.
 float pockets=floor((finish.x+.01)/2.);
 float panelSide=step(z,0.)*step(.5,pockets)+step(0.,z)*step(1.5,pockets);
 float cargo=leg*panelSide*smoothstep(.11,.137,a);
 float pocket=max(abs(y+.193)-.066,abs(x-.009)-.052);
 cloth=mix(cloth,web+.55*shell,cargo*(1.-smoothstep(-.004,.002,pocket)));
 cloth*=1.-.39*band(pocket,.003)*cargo;
 cloth+=cargo*vec3(.029,.029,.025)*band(pocket+.006,.0011);
 cloth=mix(cloth,trim*.68,cargo*band(y+.15,.004)*band(x-.01,.019));
`;
