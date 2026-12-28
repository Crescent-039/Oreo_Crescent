// Final linear-light grade and full-field shutter. HUD and chrome draw later.
// All changes preserve dark pixels except the intentional flash to white.
@fragment
fn StoryGrade(input: VeraPixel) -> @location(0) vec4f {
    let source = vera_sample_color(input.position.xy);
    let warmth = input.args.y;
    let gain = max(vec3f(0.0), vec3f(1.0) + vec3f(0.34, 0.06, -0.32) * warmth);
    let lit = min(vec3f(1.0), source.rgb * gain * input.args.x);
    let shutter = input.args.z;
    let end = vec3f(select(0.0, 1.0, shutter > 0.0));
    return vec4f(mix(lit, end, abs(shutter)), source.a);
}
