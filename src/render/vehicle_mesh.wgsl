// Vehicle meshes use VXL normals and a paletted VPL. Keep color indices for remap.
@group(0) @binding(0) var lighting: texture_2d<u32>;

struct Projected {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) color: u32,
    @location(1) @interpolate(flat) surface: u32,
}

fn safe_normalize(v: vec3f) -> vec3f {
    let len2 = dot(v, v);
    return select(vec3f(0.0), v * inverseSqrt(len2), len2 > 1e-12);
}

fn pack_normal(n: vec3f) -> u32 {
    let length1 = dot(abs(n), vec3f(1.0));
    if length1 < 1e-8 { return 0u; }
    let p = n / length1;
    var o = p.xy;
    if p.z < 0.0 {
        o = (vec2f(1.0) - abs(o.yx)) * select(vec2f(-1.0), vec2f(1.0), o >= vec2f(0.0));
    }
    let b = vec2u(round((o + vec2f(1.0)) * 7.0));
    return 1u + b.x + 15u * b.y;
}

@vertex
fn vs_main(
    @location(0) point: vec4u, @location(1) packed: vec4f,
    @location(3) x: vec4f, @location(4) y: vec4f, @location(5) z: vec4f,
    @location(6) w: vec4f, @location(7) anchor: vec4f,
) -> Projected {
    let normal = packed.xyz;
    let q = mat3x3f(x.xyz, y.xyz, z.xyz) * vec3f(point.xyz) + w.xyz;
    let xy = anchor.xy + q.xy * anchor.z;
    var out: Projected;
    out.position = vec4f(xy, 0.5 + q.z * anchor.w, 1.0);
    // Pre-HVA model-space light packed into the transform's unused 4th row.
    let light = vec3f(x.w, y.w, z.w);
    let half_vec = light + vec3f(0.0, 0.0, 1.0);
    let half_len2 = dot(half_vec, half_vec);
    let halfway = select(half_vec, half_vec * inverseSqrt(half_len2), half_len2 > 1e-12);
    let h = dot(normal, halfway);
    // W carries the configured percentage. A negative sign selects TS diffuse.
    let specular = select(max(0.0, h / (3.0 - 2.0 * h)), 0.0, w.w < 0.0);
    let intensity = max(dot(normal, light), 0.0) + specular;
    let base = select(u32(intensity * 16.0), 16u, packed.w > 0.5);
    let page = min(255u, (base * u32(abs(w.w)) + 50u) / 100u);
    let row = min(page, textureDimensions(lighting, 0).y - 1u);
    let color = textureLoad(lighting, vec2i(i32(point.w), i32(row)), 0).r;
    out.color = color;
    let rotation = mat3x3f(safe_normalize(x.xyz), safe_normalize(y.xyz), safe_normalize(z.xyz));
    out.surface = select(pack_normal(rotation * normal), 0u, color == 0u);
    return out;
}

struct Targets {
    @location(0) color: u32,
    @location(1) surface: u32,
}

@fragment
fn fs_main(in: Projected) -> Targets {
    return Targets(in.color, in.surface);
}
