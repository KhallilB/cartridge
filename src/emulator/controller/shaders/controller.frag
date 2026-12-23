#version 300 es
precision highp float;
precision highp int;
out vec4 outc;

// The controller, its traces and the agent's glass sheets on one stone table. 1 unit is about 90 px in the pane, y up.
const int KEYS = 11;
const int PULSES = 5;
const int SHEETS = 3;
const float LEAN = .1763;                 // tan(10 degrees)
const vec2 DOCK = vec2(-1.27, .13);

uniform vec2 u_size, u_jitter;            // pixels, and this frame's offset inside a pixel
uniform float u_half, u_still, u_speed;
uniform vec3 u_film, u_body, u_deep, u_metal;
uniform mat3 u_turn;                      // table to controller
uniform vec3 u_place;
uniform vec4 u_key[KEYS];                 // x, y, half width, half height
uniform vec4 u_keyLook[KEYS];             // sink, glow, angle, corner
uniform vec2 u_dye, u_edge;               // the player's colour lies between these lines
uniform vec2 u_trace[10];                 // corner x, key index
uniform vec4 u_pulse[10 * PULSES];        // age, 1 pressed or 0 released, level at release, 1 agent
uniform vec3 u_sheet[SHEETS];             // out of the cartridge, sideways, filled
uniform float u_sheetFade;
uniform sampler2D u_glyph;

#define sat(x) clamp(x, 0., 1.)
float hash(vec2 p){vec3 q=fract(vec3(p.xyx)*.1031);q+=dot(q,q.yzx+33.33);return fract((q.x+q.y)*q.z);}
float noise(vec2 p){
  vec2 i=floor(p),f=fract(p);f=f*f*f*(f*(f*6.-15.)+10.);
  return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);
}
float smin(float a,float b,float k){float h=max(k-abs(a-b),0.)/k;return min(a,b)-h*h*k*.25;}
float smax(float a,float b,float k){return -smin(-a,-b,k);}
float box(vec2 p,vec2 b,float r){vec2 q=abs(p)-b+r;return min(max(q.x,q.y),0.)+length(max(q,0.))-r;}
// A flat outline given thickness and a rounded edge.
float slab(float d,float z,float h,float r){vec2 w=vec2(d+r,abs(z)-h+r);return min(max(w.x,w.y),0.)+length(max(w,0.))-r;}
vec2 spin(vec2 p,float a){float c=cos(a),s=sin(a);return mat2(c,-s,s,c)*p;}

float bodyOutline(vec2 p){
  float b=box(p,vec2(1.20,.62),.17);
  return smax(b,((p.y-.62)+(abs(p.x)-.52)*LEAN)*.985,.06);
}
float keyOutline(int i,vec2 p){
  vec2 q=p-u_key[i].xy;
  if(u_keyLook[i].z!=0.)q=spin(q,u_keyLook[i].z);
  return box(q,u_key[i].zw,u_keyLook[i].w);
}
vec3 local(vec3 p){return u_turn*(p-u_place);}

const vec2 SHEET=vec2(.36,.21);
vec3 onSheet(int i,vec3 p){return p-vec3(DOCK.x+u_sheet[i].y,DOCK.y+.13+u_sheet[i].x,.082+.034*float(i));}

const int STONE=0,BODY=1,KEY=2,GLASS=3;
int hitId,hitKey;
float controller(vec3 p){
  vec3 q=local(p);
  float o=bodyOutline(q.xy),d=slab(o,q.z-.115,.095,.04);
  if(d>.25)return d-.08;
  float wells=1e3,keys=1e3;
  for(int i=0;i<KEYS;i++){
    float k=keyOutline(i,q.xy);wells=min(wells,k);
    float e=slab(k,q.z-.175+u_keyLook[i].x,.085,.026);
    if(e<keys){keys=e;hitKey=i;}
  }
  d=smax(d,-max(wells-.020,.135-q.z),.010);
  if(keys<d){hitId=KEY;return keys;}
  hitId=BODY;return d;
}
float scene(vec3 p){
  float c=controller(p);
  if(p.x<-.7&&u_sheetFade>0.){
    int front=-1;
    for(int i=0;i<SHEETS;i++){
      if(u_sheet[i].x<.01)continue;
      vec3 q=onSheet(i,p);
      float d=slab(box(q.xy,SHEET,.045),q.z,.019,.010);
      if(d<c){c=d;front=i;}
    }
    if(front>=0){hitId=GLASS;hitKey=front;}
  }
  if(c<p.z)return c;
  hitId=STONE;return p.z;
}
vec3 normalAt(vec3 p){
  vec2 e=vec2(.0022,-.0022);
  return normalize(e.xyy*scene(p+e.xyy)+e.yyx*scene(p+e.yyx)+e.yxy*scene(p+e.yxy)+e.xxx*scene(p+e.xxx));
}

float slanted(vec2 p){return p.x+p.y*LEAN;}
float dyed(vec2 p){
  float x=slanted(p);
  return smoothstep(u_dye.x-.012,u_dye.x+.012,x)*(1.-smoothstep(u_dye.y-.012,u_dye.y+.012,x));
}

// Light sent by one key, `s` along its trace: x is the player's, y the agent's.
vec2 lightAt(int key,float s){
  for(int n=0;n<PULSES;n++){
    vec4 e=u_pulse[key*PULSES+n];
    float age=e.x-(u_still>.5?0.:s/u_speed);
    if(age<0.)continue;
    float level=e.z*exp(-age/.055);
    if(e.y>.5)level=u_still>.5?.6:.34+.66*exp(-age/.10)*smoothstep(0.,.02,age);
    else if(u_still>.5)level=0.;
    return e.w>.5?vec2(0.,level):vec2(level,0.);
  }
  return vec2(0.);
}
// Ten traces, each from a key to the dock. x is the distance to the nearest, yz the light here.
vec3 traces(vec2 p,bool inside){
  float best=9.;vec2 light=vec2(0.);
  for(int j=0;j<10;j++){
    int key=int(u_trace[j].y);
    float y=-.375-.0195*float(j),x0=u_trace[j].x+u_place.x,xDock=DOCK.x+(4.5-float(j))*.072;
    float top=max(u_key[key].y-u_key[key].w*.3,y),s=0.,d=9.;
    if(inside&&p.y>=y){d=abs(p.x-x0)+max(p.y-top,0.);s=max(top-p.y,0.);}
    float flatRun=abs(p.y-y)+max(p.x-x0,0.)+max(xDock-p.x,0.);
    if(flatRun<d){d=flatRun;s=(top-y)+(x0-p.x);}
    if(!inside&&p.y>=y&&p.y<-.24){float up=abs(p.x-xDock);if(up<d){d=up;s=(top-y)+(x0-xDock)+(p.y-y);}}
    best=min(best,d);
    if(d<.4){vec2 h=lightAt(key,s);light+=h*(exp(-d*d/.0000605)+exp(-d*22.)*.05);}
  }
  return vec3(best,light);
}

// Soft rectangular light, seen along d.
float softbox(vec3 d,vec3 c,vec3 u,vec3 v,float s){
  float t=dot(c,normalize(cross(u,v)))/dot(d,normalize(cross(u,v)));
  if(t<=0.)return 0.;
  vec3 h=d*t-c;vec2 q=abs(vec2(dot(h,u)/dot(u,u),dot(h,v)/dot(v,v)));
  return smoothstep(1.+s,1.-s,q.x)*smoothstep(1.+s,1.-s,q.y);
}
vec3 room(vec3 d){
  vec3 c=mix(vec3(.010,.011,.014),vec3(.060,.066,.080),smoothstep(-.5,.9,d.y));
  vec3 L=normalize(vec3(-.17,.80,.62)),side=normalize(cross(L,vec3(0.,1.,0.)));
  c+=vec3(1.,.985,.96)*4.2*softbox(d,L*3.,side*1.75,normalize(cross(side,L))*.62,.16);
  float bar=slanted(d.xy-vec2(0.,.39)),shown=smoothstep(.3,.8,d.z);
  c+=vec3(.80,.88,1.)*1.05*smoothstep(-.075,-.045,bar)*smoothstep(.052,.040,bar)*shown*smoothstep(.20,.55,d.y+.12);
  c+=vec3(.80,.88,1.)*.8*smoothstep(.066,.072,bar)*smoothstep(.092,.086,bar)*shown;
  return c+vec3(.75,.85,1.)*.55*softbox(d,vec3(2.4,-.6,1.6),vec3(0.,.9,0.),vec3(.12,0.,-.18),.4);
}
const vec3 SUN=vec3(-.1277,.6011,.7890);

// Light that reaches the table after crossing the resin above it.
vec3 through(vec3 p){
  vec3 T=vec3(1.);float t=.012,open=1.,ceiling=u_place.z>.03?1.1:.6;
  for(int i=0;i<16;i++){
    vec3 q=p+SUN*t;if(q.z>ceiling)break;
    float d=scene(q);int id=hitId;
    if(d<0.){
      float step_=max(-d,.022);
      float dye=id==GLASS?u_sheet[hitKey].z:dyed(local(q).xy);
      T*=exp(-step_*(id==GLASS?u_sheetFade:1.)*mix(vec3(1.7,1.5,1.35),(1.05-u_body*.98)*13.,dye));
      t+=step_;
    }else{
      if(id!=STONE)open=min(open,mix(1.,smoothstep(0.,1.,d*9./max(t,.05)),id==GLASS?.35*u_sheetFade:.35));
      t+=max(d,.016);
    }
  }
  return T*open;
}
float occlusion(vec3 p,vec3 n){
  float a=0.;
  for(int i=1;i<4;i++){float h=.045*float(i);a+=(h-scene(p+n*h))/h*.34/float(i);}
  return sat(1.-a);
}
vec3 keyGlow(vec2 q,float falloff){
  vec3 c=vec3(0.);
  for(int i=0;i<KEYS;i++){
    float l=u_keyLook[i].y;if(l<.01)continue;
    c+=l*exp(-max(keyOutline(i,q),0.)*falloff)*mix(vec3(1.),u_film*1.25,dyed(u_key[i].xy))*(i==KEYS-1?.35:1.);
  }
  return c;
}

vec3 stone(vec3 p){
  vec3 n=vec3(0.,0.,1.);
  float grain=noise(p.xy*170.)*.5+noise(p.xy*61.+9.)*.3+noise(p.xy*23.)*.2;
  vec3 c=vec3(.029,.032,.039)*(.80+.40*grain)*(through(p+n*.006)*SUN.z*2.5+.42*occlusion(p,n));
  // light the resin gathers at its lower edge
  vec3 q=local(p);float lift=u_place.z,o=bodyOutline(q.xy+vec2(-.02,.085+lift*.7));
  float pool=exp(-pow((o-.02)/(.035+lift*.10),2.))*smoothstep(.1,-.5,q.y);
  c+=mix(vec3(.75,.80,.88),u_body*2.6+u_film*.25,dyed(q.xy))*pool*.085/(1.+lift*2.);
  vec3 tr=traces(p.xy,false);
  c*=1.-.72*smoothstep(.0095,.004,tr.x);
  c+=vec3(.10,.11,.13)*smoothstep(.004,.0,abs(tr.x-.0095))*.35;
  c+=(u_film*tr.y+vec3(.94,.97,1.)*tr.z)*1.9;
  c+=keyGlow(q.xy,9.)*.02;
  return c;
}

vec3 rainbow(float x,float w){vec3 q=(vec3(x)+vec3(1.,0.,-1.)*.006)/w;return exp(-q*q);}

// A skin of reflection over a body you can see into.
vec3 resin(vec3 p,vec3 n,vec3 rd,int id,int key){
  vec3 q=local(p),ln=u_turn*n,lr=u_turn*rd;
  bool isKey=id==KEY;
  vec2 mid=isKey?u_key[key].xy:vec2(0.),half_=isKey?u_key[key].zw:vec2(1.,.62);
  vec2 r01=(q.xy-mid)/half_;
  if(isKey)ln=normalize(ln+vec3(r01*.10,0.)*smoothstep(.8,1.,ln.z));
  else if(ln.z>.9)ln=normalize(ln+vec3(q.xy*vec2(.05,.11),0.));
  vec3 wn=ln*u_turn;
  float fresnel=.045+.955*pow(1.-max(dot(-rd,wn),0.),5.);
  vec3 bent=refract(lr,ln,.667);bent.z=min(bent.z,-.25);
  float len=min((q.z-.02)/-bent.z,.75);vec2 floor_=q.xy+bent.xy*len;
  float dy=0.;for(int i=0;i<3;i++)dy+=dyed(q.xy+bent.xy*len*(float(i)+.4)/3.)/3.;
  vec3 T=exp(-mix(vec3(1.35,1.15,1.0),(1.06-u_body*.95)*9.5,dy)*len*1.4);

  // body colour, lit from above and pooling low, as dye does
  float hy=q.y/.62,o=bodyOutline(q.xy),edge=isKey?keyOutline(key,q.xy):o;
  vec3 B=mix(vec3(.012,.014,.018),mix(u_deep*.9,u_body*1.05,smoothstep(-1.2,1.1,hy)*.6+.4),dy);
  float low=smoothstep(-.12,0.,edge)*smoothstep(.2,-.9,r01.y);
  B+=mix(vec3(.17,.19,.22),u_body*1.15+u_film*.18,dy)*low*.75;
  B*=1.-.35*smoothstep(-.10,0.,edge)*smoothstep(-.2,.9,r01.y);
  float grain=noise(floor_*61.)*.6+noise(floor_*23.)*.4;
  vec3 table=vec3(.030,.034,.042)*(.6+.8*grain)*mix(1.25,.6,dy)*(1.+.9*smoothstep(-.6,.6,q.y));

  vec3 c=vec3(0.);
  if(!isKey){
    vec2 tp=q.xy+bent.xy*(q.z-.055)/-bent.z;
    vec3 tr=traces(tp+vec2(u_place.x,0.),true);
    float in_=smoothstep(0.,-.03,bodyOutline(tp));
    c+=mix(u_metal*.55,mix(u_body*2.2,u_film*.55,.35),dy)*smoothstep(.0085,.0045,tr.x)*in_*mix(.55,.60,dy);
    c+=(u_film*tr.y*1.35+vec3(.95,.97,1.)*tr.z)*in_*1.7;
    float wells=1e3;for(int i=0;i<KEYS;i++)wells=min(wells,keyOutline(i,q.xy));
    c*=smoothstep(0.,.05,wells);
    B*=mix(.45,1.,smoothstep(0.,.075,wells));
    B+=keyGlow(q.xy,8.5)*mix(.55,.42,dy)*smoothstep(-.02,.02,wells);
  }
  c+=B*(1.-T*.82)+table*T;

  if(isKey){
    float glow=u_keyLook[key].y;
    B=mix(vec3(.052,.058,.070),mix(u_body*1.05,u_body*1.55+u_film*.05,smoothstep(-1.,1.,r01.y)),dy);
    c=B*(.72+.5*low)+mix(vec3(.30,.33,.38),u_film*.32,dy)*low;
    c+=mix(vec3(.10,.11,.13),u_body*.4,dy)*smoothstep(-.040,-.004,edge);
    c=mix(c,mix(vec3(1.45,1.5,1.6),u_body*1.5+u_film*.95,dy)*(1.-.30*smoothstep(0.,1.1,length(r01))),glow);
    // the letter sits just under the surface
    vec2 gp=q.xy+bent.xy*.035;
    vec3 g=texture(u_glyph,vec2(gp.x/2.3+.5,.5-gp.y/1.2)).rgb;
    float letter=key==KEYS-1?mix(g.b,g.g,step(.5,dyed(u_key[key].xy))):g.r;
    vec3 ink=mix(mix(vec3(.72,.76,.84),vec3(.80,.86,.98),dy),mix(vec3(.012,.014,.02),vec3(1.7),dy),glow);
    c=mix(c,ink*mix(1.,.9,glow),letter*.96*smoothstep(.7,.9,ln.z));
  }

  // the line where colour is arriving or leaving
  float x=slanted(q.xy+bent.xy*.05);
  vec2 off=vec2(x)-u_dye,lines=exp(-off*off/.000121)*u_edge,halo=exp(-abs(slanted(q.xy)-u_dye)*16.)*u_edge;
  c+=(lines.x+lines.y)*(u_film*1.1+.35)+u_film*.16*(halo.x+halo.y);
  c+=(rainbow(off.x,.013)*u_edge.x+rainbow(off.y,.013)*u_edge.y)*.34;

  // edges carry the light out, and clear edges split it
  float curve=1.-ln.z;
  c+=mix(vec3(.55,.60,.68),u_film*.55,dy)*smoothstep(.15,.9,curve)*smoothstep(-.2,-.95,ln.y)*.55;
  if(dy<.99){
    vec3 a=vec3(dot(wn,normalize(vec3(-.17,.8,.5))))-vec3(0.,.06,.12);
    c+=(smoothstep(.55,.62,a)-smoothstep(.62,.70,a))*.32*(1.-dy)*smoothstep(.02,.2,curve);
  }
  return c*(1.-fresnel)+room(reflect(rd,wn))*(fresnel*1.15+.018)*mix(1.,.8,dy);
}

// Colour crosses a sheet behind the same 10 degree line that crosses the controller.
vec3 glass(vec3 p,vec3 n,vec3 rd,int i){
  vec3 q=onSheet(i,p);
  float fill=u_sheet[i].z,x=slanted(q.xy)/.42,line=fill*2.4-1.2;
  float filled=1.-smoothstep(line-.02,line+.02,x),off=(x-line)/.05;
  float crossing=exp(-off*off)*step(.01,fill)*step(fill,.985);
  float e=box(q.xy,SHEET,.045),edge=smoothstep(-.016,-.004,e)+.22*smoothstep(-.075,-.012,e);
  vec3 clear_=vec3(.034,.039,.048)+vec3(.55,.60,.68)*edge*(.35+.65*smoothstep(-.1,.2,q.y));
  clear_+=vec3(.05)*smoothstep(.06,0.,abs(slanted(q.xy)+.10))+rainbow(e+.024,.007)*.16;
  vec3 set=mix(u_body*.8,u_body*1.5,smoothstep(-.2,.2,q.y))+u_film*.5*edge;
  float fresnel=.05+.95*pow(1.-max(dot(-rd,n),0.),5.);
  return mix(clear_,set,filled)+crossing*(u_film+.4)+room(reflect(rd,n))*fresnel;
}

vec3 film(vec3 x){
  const mat3 a=mat3(.59719,.076,.0284,.35458,.90834,.13383,.04823,.01566,.83777);
  const mat3 b=mat3(1.60475,-.10208,-.00327,-.53108,1.10813,-.07276,-.07367,-.00605,1.07602);
  x=a*x;x=(x*(x+.0245786)-.000090537)/(x*(.983729*x+.4329510)+.238081);
  return pow(sat(b*x),vec3(1./2.2));
}

void main(){
  vec2 uv=(gl_FragCoord.xy+u_jitter-.5*u_size)/(.5*u_size.x);
  const float TILT=.40;
  vec3 up=vec3(0.,cos(TILT),sin(TILT)),ahead=vec3(0.,sin(TILT),-cos(TILT));
  vec3 eye=-9.*ahead+up*.085,rd=normalize(ahead*9.+vec3(uv.x*u_half,0.,0.)+up*uv.y*u_half);
  float t=((u_place.z>.03?1.12:.62)-eye.z)/rd.z;
  for(int i=0;i<64;i++){float d=scene(eye+rd*t);if(d<.0011||t>14.)break;t+=d*.92;}
  vec3 p=eye+rd*t;scene(p);
  int id=hitId,key=hitKey;
  vec3 c;
  if(id==STONE)c=stone(p);
  else if(id==GLASS){
    c=glass(p,normalAt(p),rd,key);
    if(u_sheetFade<1.)c=mix(stone(p-rd*(p.z/rd.z)),c,u_sheetFade);
  }else c=resin(p,normalAt(p),rd,id,key);
  c*=1.-.30*smoothstep(.55,1.35,length(uv*vec2(.82,.8*u_size.x/u_size.y)));
  c=film(c*1.12)+(hash(gl_FragCoord.xy)+hash(gl_FragCoord.xy+71.)-1.)*.010;
  outc=vec4(sat(c),1.);
}
