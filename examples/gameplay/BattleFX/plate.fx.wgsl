// A small bevel, a sliding rim light and a dark slab seen at changing incidence.
fn shade(f:Fx)->vec4f {
    let angle=f.seed*18.85+f.phase*7.8;
    let flip=sin(angle);
    let thickness=.27+.66*abs(cos(angle));
    let p=vec2f(f.local.x,(f.local.y+f.local.x*flip*.09)/thickness);
    let bounds=max(abs(p.x),abs(p.y));
    let edge=1.-smoothstep(.80,.99,bounds);
    let seam=smoothstep(.55,.88,bounds);
    let lit=smoothstep(-1.,1.,-p.x*.42-p.y*.86+flip*.27);
    let highlight=pow(max(0.,.5+.5*cos(angle*1.6)),5.);
    let metal=mix(vec3f(.009,.005,.015),vec3f(.11,.051,.065),lit*lit);
    let red=vec3f(.61,.025,.009)*(.26+lit);
    let glint=vec3f(1.,.56,.28)*highlight*pow(lit,3.);
    let ember=pow(1.-f.phase,3.)*.27;
    let base=metal+vec3f(ember,.002,.002)+.12*glint;
    return vec4f(mix(base,red+glint,seam),edge);
}