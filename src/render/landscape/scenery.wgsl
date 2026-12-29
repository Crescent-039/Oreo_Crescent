// Compact lines share the categorical cell channel. The short axis is
// always local, the long axis continuous, so sleepers do not reset at seams.
fn site_detail(base:vec3f,code:u32,local:vec2f,cell:vec2f,noise:f32,rain:f32,snow:f32,stone:vec3f)->vec3f {
    let vertical=(code&1u)!=0u;
    let motif=code>>1u;
    let along=select(local.x,local.y,vertical)+select(cell.x,cell.y,vertical);
    let transverse=select(local.y,local.x,vertical)-0.5;
    let dist=abs(transverse);
    let lod=smoothstep(0.36,1.05,camera.zoom);
    let edge=0.022/max(0.32,camera.zoom);
    let grit=geo_grain(floor(vec2f(along,transverse)*vec2f(23.,21.))+geo.drift.xy*73.);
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
        let arc=abs(transverse+0.044*noise+0.021*sin(along*3.1));
        let bed=vec3f(0.278,0.224,0.141)*(0.71+0.47*grit.z);
        let channel=mix(vec3f(0.165,0.184,0.108),vec3f(0.18,0.31,0.273),saturate(geo.climate.y+rain*0.68));
        material=mix(channel,bed,smoothstep(0.086,0.145,arc));
        material*=0.68+0.39*smoothstep(-0.1,0.12,transverse);
        strength=1.-smoothstep(0.19,0.38,arc+grit.x*0.062);
    } else if motif==3u {
        let trim=0.197+noise*0.032+sin(along*5.4)*0.044+(grit.y-0.5)*0.117;
        let mass=1.-smoothstep(trim-edge,trim+edge,dist);
        let light=0.49+0.41*grit.x+0.39*smoothstep(0.15,0.32,0.18-transverse);
        let hedge=mix(vec3f(0.177,0.29,0.118),vec3f(0.498,0.317,0.106),geo.sky.z)*light;
        let shade=1.-smoothstep(0.114,0.33,abs(transverse-0.144));
        material=mix(base*(1.-0.39*shade),hedge*wet,mass);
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
