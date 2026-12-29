// The visible run can end before the authored line ends (bridge, wall
// or blocked cell). Inspect the actual profile on the nearer edge. Only
// a matching run keeps full width across that edge, including at map limits.
fn line_clearance(code:u32,cell:vec2f,u:f32)->f32 {
    let dir=select(-1,1,u>0.5);
    let near=vec2i(cell)+select(vec2i(dir,0),vec2i(0,dir),(code&1u)!=0u);
    if all(near>=vec2i(0)) && all(near<vec2i(textureDimensions(geo_field))) {
        let neighbour=u32(round(textureLoad(geo_field,near,0,0).a*255.))>>3u;
        if neighbour==code {return 0.5;}
    }
    return max(0.,0.5-abs(u-0.5));
}

// Two wheel paths in fixed, level earth. Paired central cells share the
// exact same centreline. Taper before a turn, crossing or change in width.
fn wheelway(base:vec3f, code:u32, cell:vec2f, along:f32, transverse:f32,
            noise:f32, rain:f32, snow:f32, stone:vec3f)->vec3f {
    let axis=(code&1u)!=0u;
    let motif=code>>1u;
    let paired=motif>=8u;
    let center=transverse+select(0.,select(-0.5,0.5,(motif&1u)!=0u),paired);
    let end=smoothstep(0.01,0.42,line_clearance(code,cell,along-select(cell.x,cell.y,axis)));
    let line=along+geo.drift.x*13.+0.25*select(cell.y,cell.x,axis)-0.25*(center-transverse);
    let lead=sin(line*1.66)+0.37*sin(line*3.74);
    let offset=center-0.046*lead+noise*0.046;
    let grain=surface_grains(vec2f(along,center)*vec2f(18.,31.)+geo.drift.xy*37.);
    let half=select(0.202+0.05*f32(motif-5u),select(0.287,0.366,motif>9u),paired);
    let aa=clamp(0.018/camera.zoom,0.008,0.061);
    let lateral=abs(offset)-half+0.018*sin(6.3*line+0.4*noise)+0.041*(grain.x-0.5);
    let rut=1.-smoothstep(0.023,0.062+aa,abs(lateral));
    let pressed=1.-smoothstep(0.04,0.18+aa,abs(lateral));
    let edge=1.-smoothstep(0.38,0.493,abs(center)*select(1.,0.59,paired));
    let gravel=smoothstep(0.66,0.96,grain.g+noise*0.16)*(1.-rut);
    let light=0.5+0.44*sin(2.7*line+center*3.1+noise)+0.26*(grain.z-0.5);
    let damp=base*vec3f(0.65,0.60,0.55)+vec3f(0.02,0.022,0.013);
    let dry=base*vec3f(1.22,1.24,1.17)+vec3f(0.036,0.032,0.029);
    let fill=mix(dry,damp,saturate(0.19+rain*0.92+light*0.54));
    let lip=smoothstep(0.,0.077,lateral)*(1.-smoothstep(0.06,0.14+aa,lateral));
    let bed=mix(base*(1.-0.18*pressed+0.19*lip),fill,rut*0.91);
    let grit=mix(bed,stone*vec3f(1.02,0.96,0.88),gravel*pressed*0.45);
    let fade=end*edge*smoothstep(0.32,0.91,camera.zoom)*(1.-0.82*snow);
    return mix(base,grit,geo.sea.w*fade*(0.79+0.21*grain.r));
}

// Compact lines share the categorical cell channel. The short axis is
// always local, the long axis continuous, so sleepers do not reset at seams.
fn site_detail(base:vec3f,code:u32,local:vec2f,cell:vec2f,noise:f32,rain:f32,snow:f32,stone:vec3f)->vec3f {
    let vertical=(code&1u)!=0u;
    let motif=code>>1u;
    let along=select(local.x,local.y,vertical)+select(cell.x,cell.y,vertical);
    let transverse=select(local.y,local.x,vertical)-0.5;
    if motif>=5u {
        return wheelway(base,code,cell,along,transverse,noise,rain,snow,stone);
    }
    let dist=abs(transverse);
    let lod=smoothstep(0.36,1.05,camera.zoom);
    let edge=0.022/max(0.32,camera.zoom);
    // Keep the positions of ties, rails and kerbs. Only interpolate the
    // fine material so the noise cannot cut square bites in a bank.
    let detail=surface_grains(vec2f(along,transverse)*vec2f(25.,23.)+geo.drift.xy*73.);
    let grit=saturate((detail-0.5)*1.28+0.5);
    let wet=1.-rain*0.23;
    var material=base;
    var strength=1.;
    if motif==1u {
        // Raised rail heads over old timber and sharp grey ballast.
        let track=abs(dist-0.202);
        let sleeper=abs(fract(along*3.0)-0.5);
        let tie=(1.-smoothstep(0.137,0.205+edge,sleeper))*(1.-smoothstep(0.31,0.348,dist));
        let rust=mix(vec3f(0.29,0.204,0.126),vec3f(0.21,0.19,0.155),grit.x);
        let ballast=mix(stone,vec3f(0.34,0.322,0.287),0.54)*(0.68+0.49*grit.y);
        material=mix(ballast,rust*(0.72+0.62*grit.z),mix(0.23,tie,lod))*wet;
        material*=1.-0.44*(1.-smoothstep(0.041,0.101+edge,abs(abs(transverse-0.03)-0.202)));
        let rail=1.-smoothstep(0.011,0.029+edge,track);
        let steel=mix(vec3f(0.266,0.21,0.158),vec3f(0.73,0.71,0.65),smoothstep(-0.04,0.005,dist-0.19));
        material=mix(material,steel,rail*mix(0.54,1.,lod));
        strength=1.-smoothstep(0.375,0.50,dist+(grit.z-0.5)*0.055);
    } else if motif==2u {
        // A wet slit in the bottom of an irregular, gravel-lined cut.
        // Keep both the sediment and the broken banks fixed through rain.
        let curve=transverse+0.054*noise+0.038*sin(along*2.31)+0.022*sin(along*5.91);
        let room=line_clearance(code,cell,select(local.x,local.y,vertical));
        let arc=length(vec2f(curve,max(0.,0.236-room)));
        let broken=arc+0.081*(grit.y-0.5)+0.032*sin(along*7.1);
        let width=0.046+0.056*saturate(rain+geo.climate.y);
        let channel=mix(vec3f(0.145,0.139,0.085),vec3f(0.152,0.281,0.247),saturate(geo.climate.y+rain*0.64));
        let bank=vec3f(0.29,0.216,0.126)*(0.75+0.48*grit.z);
        let rock=smoothstep(width,0.224,broken)*smoothstep(0.47,0.90,grit.x+0.24*noise);
        let bed=mix(channel,bank,smoothstep(width-0.032,width+0.059,broken));
        let moss=mix(stone*1.17,base*0.78,smoothstep(0.21,0.32,broken));
        let face=0.54+0.65*smoothstep(-0.11,0.14,curve);
        let glint=(1.-smoothstep(0.,0.037+edge,abs(arc-width)))*rain*grit.r;
        material=mix(bed,moss,rock)*face+vec3f(0.12,0.132,0.136)*glint;
        strength=(1.-smoothstep(0.135,0.316,broken))*smoothstep(0.012,0.13,room);
    } else if motif==3u {
        // Hedges grow in clumps. Leaf colour follows the trees and the
        // contact shadow survives when gaps expose the underlying soil.
        let row=along*1.57+0.12*sin(along*4.72)+geo.drift.y*43.;
        // Interpolate at the crown centres. Both the silhouette and the
        // colour must agree when the next clump takes over.
        let pair=vec2f(floor(row-0.5),121.);
        let branch=mix(geo_grain(pair),geo_grain(pair+vec2f(1.,0.)),
                       smoothstep(0.,1.,fract(row-0.5)));
        let crown=fract(row)-0.5;
        let room=line_clearance(code,cell,select(local.x,local.y,vertical));
        let arc=transverse+0.032*sin(along*4.1)+0.037*noise;
        let trim=0.142+0.126*branch.g+0.049*sin(along*5.4)+(grit.y-0.5)*0.132;
        let cap=max(0.,0.256-room);
        let d=length(vec3f(arc,crown*(0.20+0.195*branch.b),cap));
        let notch=smoothstep(0.065,0.19,min(fract(row),1.-fract(row)));
        let mass=(1.-smoothstep(trim-edge,trim+edge,d))*mix(0.68,1.,notch);
        let lit=1.-smoothstep(-0.16,0.098,arc+0.046*sin(crown*6.283185)+grit.y*0.094);
        let green=mix(vec3f(0.14,0.255,0.092),vec3f(0.369,0.434,0.148),branch.r);
        let autumn=mix(vec3f(0.327,0.209,0.068),vec3f(0.72,0.46,0.11),branch.g);
        let leaf=mix(green,autumn,geo.sky.z)*(0.49+0.32*lit+0.42*grit.x);
        let bud=pow(grit.z,5.)*lit*lod*vec3f(0.21,0.22,0.06);
        let shade=1.-smoothstep(0.088,0.31,length(vec2f(arc-0.112,crown*0.19)));
        material=mix(base*(1.-0.41*shade),(leaf+bud)*wet,mass);
        strength=(1.-smoothstep(0.394,0.50,dist))*smoothstep(0.012,0.135,room);
    } else if motif==4u {
        let joint=abs(fract(along*1.45)-0.5);
        let kerb=0.49+0.41*grit.y+0.13*grit.z;
        let gap=1.-smoothstep(0.014,0.067,joint);
        material=mix(stone,vec3f(0.57,0.53,0.437),0.58)*kerb*wet*(1.-gap*0.51);
        material*=0.71+0.39*smoothstep(-0.28,-0.16,transverse);
        let stripe=smoothstep(0.15,0.19,dist)*(1.-smoothstep(0.23,0.27,dist));
        material=mix(material,vec3f(0.171,0.151,0.11),stripe*(0.36+0.34*grit.y));
    } else {return base;}
    let frost=mix(vec3f(0.64,0.72,0.78),vec3f(0.95),grit.x);
    material=mix(material,frost,saturate(snow*(0.54+0.44*grit.y)));
    return mix(base,material,strength);
}
