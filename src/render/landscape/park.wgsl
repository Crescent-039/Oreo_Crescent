// Slots 0..63 are the native woodland and ground cover. Named families
// are one-based like the map IDs. One park page holds four forms per family.
fn park_family(stamp:f32)->u32 {
    return u32(max(0.,stamp-60.)) / 4u;
}

fn evergreen_species(f:u32)->bool {
    return f==6u || f==7u || f==12u || f==14u || f==16u;
}

fn specimen_span(f:u32)->f32 {
    return PARK_SPANS[f-1u];
}

// Share the same debris silhouettes as native trees, but keep the
// shortened wood inside the mature plant's reach. A cycad is mostly frond.
fn fragment_scale(f:u32, form:u32)->vec2f {
    if f==12u {return vec2f(0.66,vec4f(0.29,0.23,0.43,0.28)[form]);}
    if f==16u {return vec2f(0.72,vec4f(0.84,0.78,0.90,0.58)[form]);}
    if f==6u && form==2u {return vec2f(0.72,0.68);}
    return vec2f(1.);
}

// Prefer groups in the same soil and elevation band, with occasional
// volunteers. Vegetation cover and exclusion tests still precede this choice.
fn woodland_species(old:f32, edge:bool, habit:f32, k:vec3f, n:vec3f, stand:f32, roll:f32)->f32 {
    let climate=geo.climate.z;
    let pick=min(3.,floor(roll*4.));
    let place=0.5+stand;
    var f=0u;
    if edge && climate==4. && n.z<0.73 {
        f=select(12u,16u,place>0.50);
    } else if edge && climate!=1. && n.z<0.83 {
        f=select(8u,9u,habit>0.53);
    } else if old>=16. {
        if place<0.39 || climate==1. {f=6u;}
        else if place>0.72 && climate==4. {f=14u;}
        else if place>0.65 && climate==0. {f=select(10u,11u,k.z>0.21);}
        else {f=7u;}
    } else if climate==1. {
        f=13u;
    } else if climate==2. || climate==3. {
        f=select(14u,15u,place>0.50);
    } else if old>=12. {
        f=select(2u,13u,place>0.40);
    } else if place<0.33 {
        f=select(1u,15u,habit<0.29);
    } else if place>0.66 {
        f=select(3u,4u,habit<0.60);
    } else {
        f=select(1u,5u,place>0.55 && k.y<0.51);
    }
    return 60.+f32(f)*4.+pick;
}

// RGB response of shaded foliage, ordinary leaves, lit edges and glints.
// No image, leaf pattern or silhouette is stored here. The branch and
// blade normals decide which part of the ramp each texel should receive.
const LEAF_INK = array<vec4u,64>(
// GWT01
    vec4u(0x112109u,0x375711u,0x6b9125u,0x97be3au),
    vec4u(0x191c09u,0x465510u,0x789028u,0xb2c94au),
    vec4u(0x101f0au,0x255318u,0x50872eu,0x75b447u),
    vec4u(0x0d170au,0x203e0bu,0x486c14u,0x689726u),
// GWT02
    vec4u(0x1c2709u,0x426111u,0x79a325u,0xa8cc47u),
    vec4u(0x212609u,0x466513u,0x7ca030u,0xaccd4eu),
    vec4u(0x17250au,0x35601bu,0x5e9a39u,0x88c957u),
    vec4u(0x11200bu,0x1f4c16u,0x4b812cu,0x72b044u),
// GWT03
    vec4u(0x343d0du,0x748017u,0xb7c637u,0xd2da5bu),
    vec4u(0x263109u,0x677d1fu,0xa8c242u,0xcbda5bu),
    vec4u(0x40320fu,0x816c14u,0xc4a830u,0xd9c958u),
    vec4u(0x26310au,0x627516u,0xabbb2eu,0xc7d959u),
// GWT04
    vec4u(0x1a210au,0x475710u,0x788f26u,0xa0b93fu),
    vec4u(0x112709u,0x406010u,0x6c9823u,0x9cc73cu),
    vec4u(0x0e1f0bu,0x244b12u,0x508830u,0x7ebf4eu),
    vec4u(0x3c2f0eu,0x7e6913u,0xc4a830u,0xdcc059u),
// GWT05
    vec4u(0x102809u,0x3b5a10u,0x699623u,0x95c435u),
    vec4u(0x162c08u,0x436013u,0x7a9f2cu,0xa5cb45u),
    vec4u(0x142709u,0x425e12u,0x738f2bu,0xa2c152u),
    vec4u(0x0e220bu,0x325a19u,0x5c9838u,0x84c554u),
// GWT06
    vec4u(0x0c1b0du,0x1f4426u,0x487448u,0x78a367u),
    vec4u(0x0f2a1cu,0x2c5b53u,0x578c7eu,0x7fb6a3u),
    vec4u(0x192f0cu,0x4c602cu,0x79944fu,0xa3be6cu),
    vec4u(0x0c1b0du,0x133528u,0x35603au,0x598553u),
// GWT07
    vec4u(0x171e0au,0x3d441fu,0x667b3du,0x8da55cu),
    vec4u(0x20220bu,0x475228u,0x6e8746u,0x99b265u),
    vec4u(0x18230fu,0x3e4323u,0x5c6e42u,0x78a268u),
    vec4u(0x121d0du,0x344420u,0x647450u,0x8a9867u),
// GWT08
    vec4u(0x2e320bu,0x727e18u,0xb0c034u,0xcfda5bu),
    vec4u(0x272c09u,0x596d15u,0x91a727u,0xb8d04bu),
    vec4u(0x2d320bu,0x66791du,0xa4b840u,0xcad95au),
    vec4u(0x372e0eu,0x826e16u,0xbfb432u,0xd4d651u),
// GWT09
    vec4u(0x34430du,0x727d16u,0xacbd2fu,0xc7d54du),
    vec4u(0x3a460eu,0x78891eu,0xb0c942u,0xd3db5eu),
    vec4u(0x1d3008u,0x486814u,0x799f26u,0xa2ca42u),
    vec4u(0x3d450fu,0x788418u,0xbdbf34u,0xd5d856u),
// GWT10
    vec4u(0x45270cu,0x845010u,0xc07424u,0xd29141u),
    vec4u(0x49210bu,0x823d10u,0xb2611eu,0xd37f3eu),
    vec4u(0x553d12u,0x907418u,0xcd9c41u,0xd9bd52u),
    vec4u(0x2f1408u,0x642c0cu,0x984c14u,0xc65e2eu),
// GWT11
    vec4u(0x491508u,0x8e3713u,0xc15929u,0xd9704bu),
    vec4u(0x58290cu,0x9d5115u,0xcc7834u,0xd59349u),
    vec4u(0x421208u,0x88200cu,0xbc381cu,0xcf553eu),
    vec4u(0x381108u,0x74210du,0xa43c18u,0xce533cu),
// GWT12
    vec4u(0x19350bu,0x456f16u,0x69a23au,0x7ab947u),
    vec4u(0x33480du,0x64871du,0x9bae25u,0xb4c83au),
    vec4u(0x12260cu,0x315c22u,0x508830u,0x66a33du),
    vec4u(0x1b2f0au,0x3f6d1bu,0x6ba63eu,0x7bbc4bu),
// GWT13
    vec4u(0x233117u,0x435e28u,0x85a447u,0xb2ca69u),
    vec4u(0x292e13u,0x596d23u,0x93aa41u,0xbccc61u),
    vec4u(0x1b2a1bu,0x375632u,0x628349u,0x91ac69u),
    vec4u(0x1e2616u,0x324620u,0x658934u,0x88a850u),
// GWT14
    vec4u(0x101d14u,0x234533u,0x48734au,0x799950u),
    vec4u(0x161e13u,0x354327u,0x648236u,0x8ca352u),
    vec4u(0x142820u,0x305441u,0x568365u,0x82ad7au),
    vec4u(0x111f15u,0x223522u,0x415d30u,0x75864fu),
// GWT15
    vec4u(0x18220cu,0x344b15u,0x668728u,0x98b94bu),
    vec4u(0x1e250fu,0x3c4719u,0x7a8028u,0xa3a348u),
    vec4u(0x23290bu,0x4b5515u,0x838e2eu,0xafab48u),
    vec4u(0x142617u,0x2b4220u,0x4f762fu,0x809d4bu),
// GWT16
    vec4u(0x112411u,0x24522cu,0x4c893cu,0x7ec659u),
    vec4u(0x1d2810u,0x395a1du,0x719230u,0xaaca50u),
    vec4u(0x0f2117u,0x224e2du,0x428446u,0x70b258u),
    vec4u(0x18280cu,0x345623u,0x6a922cu,0x9cc549u),
);

fn rgb_leaf(word: u32) -> vec3f {
    return vec3f((vec3u(word)>>vec3u(16u,8u,0u))&vec3u(255u))/255.;
}

// Close views can resolve two sides of a blade inside the coarser spray.
// Work in the flexed branch's own space and taper each facet to its edges.
// Below native sampling the atlas already supplies the integrated light.
fn leaf_fold(p:vec2f, family:u32, id:f32, scale:f32)->f32 {
    let hanging=family==8u || family==9u;
    let needles=family==6u || family==7u || family==10u || family==11u || family==14u;
    let q=select(vec2f(p.x+0.31*p.y,p.y-0.38*p.x)*vec2f(0.48,0.63),
                 vec2f(p.x+0.079*p.y,p.y-0.19*p.x)*vec2f(0.66,0.34),hanging);
    let k=geo_grain(floor(q)+vec2f(37.,59.)*id)-0.5;
    let offset=fract(q)-0.5-0.14*k.xy;
    let axis=normalize(select(vec2f(0.87,1.84*k.y),vec2f(0.42*k.y,1.),hanging));
    let along=dot(offset,axis);
    let across=dot(offset,vec2f(-axis.y,axis.x));
    let taper=max(0.,1.-abs(along)*2.4);
    let radius=select(0.36,0.245,needles)*taper;
    let footprint=0.34/scale;
    let cover=1.-smoothstep(max(0.,radius-footprint),radius+footprint,abs(across));
    let crease=1.-2.*smoothstep(-footprint,footprint,across);
    return (0.20*crease+0.35*k.z)*cover*taper;
}

fn garden_pigment(f:u32, form:u32, hue:f32, sun:f32)->vec3f {
    let stops=LEAF_INK[(f-1u)*4u+form];
    let hanging=f==8u || f==9u;
    let spruce=f==6u;
    var transmission=select(1.,0.89,hanging);
    if spruce {transmission=1.21;}
    if f==10u || f==11u {transmission=1.065;}
    if f==12u || f==14u {transmission=0.80;}
    let fronds=f==12u || f==16u;
    let spread=select(select(1.05,1.,hanging || f==10u || spruce),1.29,fronds);
    var raw=saturate((sun*transmission-0.42)*spread+0.42);
    // Only the long exposed willow blades catch these slivers of light.
    if f==8u {raw=saturate(raw+0.069*smoothstep(0.51,0.89,raw));}
    if f==10u || f==11u {raw-=0.063*smoothstep(0.63,1.,raw);}
    // Broad leaf facets scatter more into midtones than needle clusters.
    let broad=f<=5u || f==13u || f==15u;
    let v=select(raw,raw*(1.103-0.163*raw),broad);
    let low=mix(rgb_leaf(stops.x),rgb_leaf(stops.y),saturate((v-0.05)/0.37));
    let mid=mix(low,rgb_leaf(stops.z),saturate((v-0.42)/0.42));
    let peak=mix(mid,rgb_leaf(stops.w),saturate((v-0.84)/0.16));
    // Diffuse skylight fills the interior of each group. Leave headroom
    // for reflections on the outermost leaf facets and for point lights.
    let tint=mix(vec3f(0.93,0.95,1.04),vec3f(1.09,1.05,0.92),hue);
    let scatter=vec3f(0.009,0.017,0.012)*(1.-v);
    let bounce=select(vec3f(1.055,1.106,1.125),vec3f(0.904,1.056,1.092),f==7u);
    let foliage=select(peak,peak*vec3f(0.99,1.036,1.028),f==3u || f==5u || f==7u);
    let leaf=(foliage*bounce+scatter)*tint;
    if evergreen_species(f) {return leaf*(1.-geo.sky.w*0.10+geo.drift.w*0.058);}
    let autumn=geo.sky.z;
    let spring=geo.drift.w;
    let winter=geo.sky.w;
    let copper=mix(vec3f(0.56,0.18,0.026),vec3f(0.70,0.41,0.072),hue);
    let gold=hanging || f==13u;
    let response=(0.29+1.52*v);
    let turning=select(copper,vec3f(0.65,0.50,0.09),gold)*response;
    let red=f==10u || f==11u;
    let fresh=select(leaf,vec3f(0.315,0.44,0.127)*response,red && geo.options.w>0.);
    let summer=mix(fresh,vec3f(0.41,0.515,0.14)*response,spring*(0.31+0.39*v));
    return mix(summer,select(turning,leaf,red),saturate(autumn*(0.78+0.48*hue)+winter*0.72));
}

fn flower_cluster(form:u32, sun:f32, petals:f32)->vec3f {
    var tint=vec3f(0.875,0.192,0.251);
    if form==1u {tint=vec3f(1.,0.534,0.70);}
    if form==2u {tint=vec3f(0.77,0.735,0.624);}
    if form==3u {tint=vec3f(0.721,0.35,0.781);}
    return tint*(0.51+0.86*sun)+vec3f(0.14,0.074,0.066)*smoothstep(0.44,0.93,petals*sun);
}
