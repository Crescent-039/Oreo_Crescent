// Convert a projected TMP pixel back to the matching point in the contact
// texture. At height h a point q projects to local = q - (h/2, h/2).
// Solve the clamped planes from ground_height_leptons in that coordinate
// system. A single-height clamp would cut the tall ramps in half.
fn geo_footprint(diamond: vec2f, ramp: u32) -> vec2f {
    let offset = vec2f((diamond.x - 30.0) / 60.0, diamond.y / 30.0);
    let local = vec2f(offset.y + offset.x, offset.y - offset.x);
    let sum = local.x + local.y;
    let diff = local.y - local.x;
    var rise = 0.0;
    switch ramp {
        case 1u: { rise = 2.0 * local.x; }
        case 2u: { rise = 2.0 * local.y; }
        case 3u: { rise = (1.0 - local.x) / 1.5; }
        case 4u: { rise = (1.0 - local.y) / 1.5; }
        // An uphill diagonal parallel to the view ray has zero projected
        // area. Extend the visible flat portion of 5 and 9 to that line.
        // Ramp 13 collapses entirely, so choose the midpoint of each ray.
        case 5u: { rise = 0.0; }
        case 6u: { rise = diff; }
        case 7u: { rise = 0.5 * (1.0 - sum); }
        case 8u: { rise = -diff; }
        case 9u, 13u: { rise = 1.0; }
        case 10u, 14u: { rise = 1.0 + diff; }
        case 11u, 15u: { rise = 1.0 - 0.5 * sum; }
        case 12u, 16u: { rise = 1.0 - diff; }
        case 17u, 18u, 19u, 20u: { rise = 0.5; }
        default: {}
    }
    let limit = select(1.0, 2.0, ramp >= 13u && ramp <= 16u);
    return local + vec2f(0.5 * clamp(rise, 0.0, limit));
}
