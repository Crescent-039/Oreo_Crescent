// ChronoFold. Endpoints are projected from deck XYZ on every draw. All
// distances below are in unzoomed world pixels (one ground cell is 60x30).
struct Pulse {
    endpoints: vec4f,
    clock: vec4f,
}
struct Params {
    clip: vec4f,
    settings: vec4f,
    pulses: array<Pulse, 5>,
}
@group(0) @binding(0) var field: texture_2d<f32>;
@group(0) @binding(1) var bilinear: sampler;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var ribbons: texture_2d<f32>;

@vertex fn vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let p = array<vec2f,3>(vec2f(-1.0,-1.0),vec2f(3.0,-1.0),vec2f(-1.0,3.0));
    return vec4f(p[index],0.0,1.0);
}

const deep = vec3f(0.008,0.092,0.73);
const blue = vec3f(0.014,0.33,1.42);
const cyan = vec3f(0.18,1.02,1.65);
const ice = vec3f(1.44,2.31,2.72);

struct Lens {
    bend: vec2f,
    dispersion: vec2f,
    absorption: vec3f,
    glow: vec3f,
}

fn sum(a: Lens, b: Lens) -> Lens {
    return Lens(a.bend+b.bend, a.dispersion+b.dispersion,
                a.absorption+b.absorption, a.glow+b.glow);
}

fn g(d: f32, w: f32) -> f32 {
    let t = d / w;
    return exp2(-t*t);
}

fn perp(v: vec2f) -> vec2f {
    return vec2f(-v.y,v.x);
}

fn hash(p: vec2f) -> f32 {
    let t = fract(vec3f(p.xyx) * vec3f(0.1031,0.1030,0.0973));
    let r = t + dot(t,t.yzx + 33.33);
    return fract((r.x+r.y)*r.z);
}

// Bilinear particle art, originally exported by Oreo Workbench. Half-pixel
// insets keep four adjacent atlas frames out of each other's footprints.
fn sample_art(p: vec2f, frame: f32) -> vec4f {
    let k = clamp(floor(frame),0.0,63.0);
    let cell = vec2f(k%8.0, floor(k/8.0));
    let uv = (cell*256.0 + 0.5 + saturate(p)*255.0)/2048.0;
    let s = textureSampleLevel(ribbons,bilinear,uv,0.0);
    return vec4f(s.rgb*s.a,s.a);
}

fn art(p: vec2f, frame: f32) -> vec4f {
    if (params.settings.w < 0.5 || any(abs(p) > vec2f(0.5))) {
        return vec4f(0.0);
    }
    return mix(sample_art(p+0.5,frame),sample_art(p+0.5,frame+1.0),fract(frame));
}

// Great-circle caustics are drawn on the refracting surface itself. Their
// different inclinations and angular velocities avoid a flat spinning decal.
fn caustic(n: vec3f, phase: f32, slope: f32, bias: f32) -> vec3f {
    let side = vec2f(cos(phase),sin(phase));
    let track = normalize(vec3f(side.x, slope, side.y));
    let dist = dot(n,track)-bias;
    let longitude = dot(n.xz,vec2f(-side.y,side.x));
    let weight = 0.12 + 0.88*g(longitude-0.42,0.47);
    return weight * (cyan*g(dist,0.010) + blue*0.52*g(dist,0.054));
}

fn bubble(p: vec2f, time: f32, collapse: f32) -> Lens {
    var f: Lens;
    let arrive = smoothstep(-1.0,7.0,time);
    let r0 = (94.0+1.6*sin(time*0.13)) * (0.28+0.72*arrive) * (1.0-0.48*collapse);
    let q = (p+vec2f(0.0,0.395*r0))/r0;
    let r = length(q);
    if (r > 1.76) { return f; }
    let dir = q/max(0.0001,r);
    let tangent = perp(dir);
    let t = time*0.074;
    let h = sqrt(max(0.0,1.0-r*r));
    let normal = vec3f(q,h);
    let mask = (1.0-smoothstep(0.96,1.015,r));
    let wave = sin(r*23.0-t*2.7+2.2*q.y+1.1*sin(3.7*q.x+t));
    let strength = (0.48+arrive*0.52)*(1.0-collapse);
    // A magnifying, slowly sheared core and a strongly reversing annulus.
    // Their opposing gradients make the straight ground stripes visibly fold.
    let rim = g(r-1.0,0.11);
    let outer = g(r-1.13,0.20);
    let twist = 0.14 + 0.035*sin(t+4.2*q.y);
    let center = g(r-0.48,0.374);
    f.bend = strength*r0*(dir*(-0.142*center*r+0.157*rim-0.074*outer+0.035*outer*wave)
             + tangent*(twist*r*mask+0.075*outer*wave));
    f.dispersion = strength * dir*(0.7*mask+2.65*rim+0.7*outer);
    let fresnel = (1.0-h)*(1.0-h);
    let front = g(r-0.976,0.010);
    let sheen = g(r-0.94,0.048);
    let fog = 0.52*mask + 0.65*rim;
    f.absorption = strength*vec3f(1.45,0.68,0.075)*fog;
    f.glow = (blue*(0.29+0.34*fresnel)+deep*0.36)*mask
             + (front*cyan*0.91+sheen*blue*0.68+rim*blue*0.4)
             + deep*outer*(0.21+wave*0.10);
    if (r < 1.0) {
        let hot = g(length(normal-vec3f(-0.46,-0.72,0.52)),0.26);
        let filament = 0.70*caustic(normal,t*0.77,-0.39,0.14)
                     + 0.46*caustic(normal,-t*0.91,0.64,-0.24)
                     + 0.37*caustic(normal,1.62+t*0.43,2.48,0.09);
        f.glow += mask*(0.33*hot*cyan+filament);
    }
    let orbit = vec2f(p.x,p.y+1.0)*vec2f(1.0,2.0);
    let ring = length(orbit)/r0;
    let flicker = 0.56+0.44*cos(t*2.6+dir.x*6.0+dir.y*13.0);
    f.glow += (cyan*g(ring-1.035,0.014)+blue*g(ring-1.025,0.07))*0.77*flicker;
    let streaks = art((p+vec2f(0.0,r0*0.31))/(r0*3.02),20.0+6.8*sin(0.71*t));
    f.glow += streaks.rgb*0.57;
    f.glow *= strength;
    return f;
}

// A tapered packet travels the full distance from terrain to the upper
// edge in about two ticks. The detached filaments lag behind the core.
fn column(p: vec2f, ceiling: f32, age: f32, down: bool) -> Lens {
    var f: Lens;
    if (age < 0.0 || age > 10.0 || p.y > 20.0 || abs(p.x)>97.0) { return f; }
    let x = p.x;
    let z = -p.y;
    let along = saturate(z/max(ceiling,42.0));
    let u = select(along,1.0-along,down);
    let a = age - 2.1*u;
    if (a < -0.68) { return f; }
    let head = g(a,0.34);
    let bright = smoothstep(-0.60,0.06,a)*(1.0-smoothstep(1.9,6.45,a));
    let tail = smoothstep(-0.12,1.1,a)*(1.0-smoothstep(3.5,7.7,a));
    let root = g(z,53.0);
    let width = (4.0 + 6.0*root + 5.0*head)*(0.42+bright*0.8);
    let cut = smoothstep(-14.0,5.0,z);
    let energy = (bright + head*0.79)*cut;
    let wav = sin(0.026*z - 0.84*age + 1.7*root);
    let crown = width * (1.88 + 0.22*wav);
    let core = g(x,width);
    let aura = g(x,2.75*width);
    let scatter = g(x,26.0+root*22.0);
    f.glow = energy*(ice*core*3.0 + cyan*aura*0.95 + blue*scatter*0.93);
    f.glow += energy*(blue*0.56+cyan*0.20)*g(abs(x)-crown,1.34);
    // Ionized silk at both edges, short segments racing with the pulse.
    let t = select(z,-z,down);
    let spread = 12.0+11.0*root+2.8*sin(z*0.047);
    let coord = floor(vec2f(x*0.72,(t-54.0*age)*0.027));
    let grain = hash(coord);
    let whiskers = smoothstep(0.80,1.0,grain)*g(x,spread*1.92);
    let braid = g(x+wav*spread,1.27) + g(x-1.13*spread*sin(1.64+z*0.023+age*0.52),0.92);
    f.glow += cut*tail*(0.8*cyan*braid + 1.55*cyan*whiskers);
    f.bend = vec2f(sign(x)*5.5*aura,-6.0*scatter)*energy;
    f.dispersion = vec2f(3.7*sign(x)*aura*energy,0.0);
    f.absorption = vec3f(0.45,0.12,0.0)*energy*scatter;
    return f;
}

fn flash(p: vec2f, age: f32, down: bool) -> Lens {
    var f: Lens;
    if (age < -1.5 || age > 15.0) { return f; }
    let q = vec2f(p.x,p.y*1.9);
    let r = length(q);
    let n = q/max(r,0.1);
    let hot = g(age-0.7,1.85);
    let shock = max(0.0,age+0.5);
    let level = smoothstep(-1.25,0.0,age)*(1.0-smoothstep(3.0,13.0,age));
    let radius = select(31.0,20.0,down)+shock*(18.6-0.55*shock);
    let shell = r-radius;
    let glint = (0.75+0.25*sin(n.x*17.0+n.y*11.0+age*2.0));
    let energy = g(r,44.0)*hot;
    f.glow = energy*(ice*g(r,18.0)*3.0+cyan+blue*1.32);
    f.glow += level*glint*(cyan*1.32*g(shell,2.25)+blue*0.76*g(shell,10.4));
    f.glow += hot*cyan*1.05*g(p.y+3.0,1.26)*g(p.x,77.0);
    f.glow += hot*blue*0.62*g(length(p+vec2f(0.0,17.0)),81.0);
    f.bend = n*level*vec2f(9.0,5.7)*(g(shell,10.0)-0.61*g(shell-14.0,11.0));
    f.dispersion = n*level*2.5*g(shell,13.0);
    return f;
}

fn reconstruction(p: vec2f, age: f32, span: f32) -> Lens {
    var f: Lens;
    let t = age/span;
    if (t < -0.07 || t > 1.18) { return f; }
    let fade = smoothstep(-0.065,0.05,t)*(1.0-smoothstep(0.79,1.17,t));
    let film = art((p+vec2f(0.0,27.0))/277.0,clamp(4.0+t*55.0,0.0,63.0));
    let p0 = length(p*vec2f(1.0,1.92));
    let r = 95.0+sin(t*4.8)*6.0;
    let pulse = g(p0-r,1.2)+0.27*g(p0-r-4.8,2.8);
    let rise = 61.0*t;
    let cell = floor(vec2f(p.x*0.49,(p.y+rise)*0.18));
    let drop = hash(cell);
    let dot_glow = smoothstep(0.927,1.0,drop)*g(p.x,66.0)*g(p.y+rise,27.0);
    // Keep the bright Workbench filaments outside the formation. The
    // bodies already emit light of their own, particularly the tank
    // directly under the column. Preserve its changing silhouette.
    let open = smoothstep(19.0,104.0,length((p+vec2f(0.0,11.0))*vec2f(1.0,1.38)));
    let veil = mix(0.085,0.96,open);
    let strands = film.rgb*(1.09-0.38*t)*veil;
    f.glow = fade*(strands + 0.29*pulse*cyan + dot_glow*0.56*cyan);
    f.absorption = fade*(vec3f(0.49,0.27,0.06)*film.a*veil+vec3f(0.05,0.023,0.0)*g(p0,103.0));
    return f;
}

fn ray(pixel: vec2f) -> vec4f {
    let uv = clamp(pixel, params.clip.xy+0.5,params.clip.zw-0.5)/vec2f(textureDimensions(field));
    let sample_color = textureSampleLevel(field,bilinear,uv,0.0);
    if (params.settings.z > 0.5) {
        return vec4f(srgb_encode(sample_color.rgb),sample_color.a);
    }
    return sample_color;
}

@fragment fn fragment(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let zoom = max(params.settings.x,0.01);
    var result: Lens;
    for (var i=0; i<i32(params.settings.y); i+=1) {
        let shot = params.pulses[i];
        let src = (pos.xy - shot.endpoints.xy)/zoom;
        let dst = (pos.xy - shot.endpoints.zw)/zoom;
        let age = shot.clock.x;
        // Zero is a held selection. For committed casts each end is
        // independently visible (bit 0 departure, bit 1 arrival).
        let ends = u32(shot.clock.w);
        if (ends == 0u) {
            result = sum(result,bubble(src,age+1.0,0.0));
        } else {
            if ((ends & 1u) != 0u && age <= 18.0 && abs(src.x)<208.0) {
                if (age<5.0) {
                    result = sum(result,bubble(src,max(6.0,shot.clock.y+age),smoothstep(0.0,5.0,age)));
                }
                result = sum(result,column(src,(shot.endpoints.y-params.clip.y)/zoom,age,false));
                result = sum(result,flash(src,age-1.0,false));
            }
            if ((ends & 2u) != 0u && abs(dst.x)<208.0) {
                result = sum(result,column(dst,(shot.endpoints.w-params.clip.y)/zoom,age-3.0,true));
                result = sum(result,flash(dst,age-5.5,true));
                result = sum(result,reconstruction(dst,age-5.2,shot.clock.z));
            }
        }
    }
    if (all(result.glow<vec3f(0.001)) && dot(result.bend,result.bend)<0.001) { discard; }
    let px = pos.xy+result.bend*zoom;
    let dif = result.dispersion*zoom;
    let c = ray(px);
    let base = vec3f(ray(px-dif).r,c.g,ray(px+dif).b)*exp(-result.absorption);
    let out_rgb = 1.0 - (1.0-clamp(base,vec3f(0),vec3f(1)))*exp(-result.glow);
    if (params.settings.z > 0.5) { return vec4f(srgb_decode(out_rgb),c.a); }
    return vec4f(out_rgb,c.a);
}
