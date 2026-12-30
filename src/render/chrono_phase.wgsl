// Shared by the live voxel image and Z-tested SHP/GLB picture blitters.
// The input is already palette-lit. The final material is linear RGB, with
// straight alpha as expected by both world pipelines.
const FX_CHRONO_PHASE: u32 = 0x4000u;

fn chrono_palette_flags(flags: u32) -> u32 {
    // Metadata is not a colour conversion. Preserve the regular palette
    // (including the house remap) all the way to the trailing edge.
    return select(flags, flags & 0xbfffu, (flags & FX_CHRONO_PHASE) != 0u);
}

fn chrono_hash(p: vec2i) -> f32 {
    let k = bitcast<vec2u>(p);
    var h = (k.x * 0xb5297a4du) ^ (k.y * 0x68e31da4u);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    return f32(h ^ (h >> 16u)) * (2.0 / 4294967296.0) - 1.0;
}

fn chrono_noise(p: vec2f) -> f32 {
    let ij = vec2i(floor(p));
    let f = fract(p);
    let u = f * f * (vec2f(3.0) - 2.0 * f);
    let a = mix(chrono_hash(ij), chrono_hash(ij + vec2i(1, 0)), u.x);
    let b = mix(chrono_hash(ij + vec2i(0, 1)), chrono_hash(ij + vec2i(1, 1)), u.x);
    return mix(a, b, u.y);
}

fn chrono_phase_color(
    color: vec4f, flags: u32, world: vec2f, center_x: f32, top_height: vec2f,
) -> vec4f {
    // One cut across the full actor. Neither an independently padded
    // turret sprite nor the camera's zoom changes the noise coordinates.
    let progress = f32((flags >> 16u) & 4095u) / 4095.0;
    let seed = f32(flags >> 28u);
    let height = max(top_height.y, 1.0);
    let local = vec2f(world.x - center_x, top_height.x + height - world.y);
    let q = local / height;
    // As in the workbench phase material, the noise is fixed in actor
    // space. Only the cut advances, so a frame cannot dissolve twice.
    let uv = q * 5.5 + vec2f(2.72 + seed * 1.83, -3.15 - seed * 3.77);
    let jitter = 0.66 * chrono_noise(uv)
        + 0.24 * chrono_noise(uv.yx * 2.17 + vec2f(11.8))
        + 0.10 * chrono_noise(uv * 4.63 - vec2f(7.4));
    let cut = clamp(0.11 * q.x + 0.15 * jitter, -0.17, 0.17);
    let d = (progress - 0.5) * 1.34 + 0.5 - q.y + cut;
    let ends = smoothstep(0.0, 0.10, progress) * (1.0 - smoothstep(0.88, 1.0, progress));

    // A very faint isometric lattice leads the arriving hull. Only pixels
    // of the current silhouette can light up, including the real barrel.
    let lattice = abs(fract(vec2f(local.y + local.x * 0.5, local.y - local.x * 0.5)
        / 5.8 + vec2f(0.5)) - vec2f(0.5));
    let wire = 1.0 - smoothstep(0.018, 0.105, min(lattice.x, lattice.y));
    let scan = 0.5 + 0.5 * cos(local.y * 1.74 - progress * 23.0 + seed);
    let preview = (0.045 + 0.51 * wire + 0.055 * scan)
        * smoothstep(-0.68, -0.05, d);
    // A white-hot filament and a broader cyan fringe resolve back to the
    // real texture behind the front. Fade both at either end of the sweep.
    let hot = exp2(-abs(d) * 34.0);
    let fringe = exp2(-abs(d) * 10.0);
    let formed = smoothstep(-0.045, 0.04, d);
    let alpha = mix(min(1.0, preview + 0.60 * fringe + 0.46 * hot) * ends, 1.0, formed);
    let hologram = vec3f(0.002, 0.045, 0.31) + vec3f(0.005, 0.19, 0.44) * wire;
    let tint = mix(hologram, vec3f(0.012, 0.62, 1.0), clamp(fringe * 1.20, 0.0, 1.0));
    let glow = mix(tint, vec3f(0.85, 1.0, 1.0), hot);
    let rgb = mix(color.rgb, glow, ends * (1.0 - smoothstep(0.01, 0.125, d)));
    // Transparent fragments must not stamp depth over a visible hull behind.
    if (color.a * alpha <= 0.001) { discard; }
    return vec4f(rgb, color.a * alpha);
}
