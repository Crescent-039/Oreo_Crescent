use super::{ProjectileCoord as P, ProjectileVelocity as V};
use crate::util::native_x87::NativeF64Bits;

// StraightTrajectory::OnUnlimbo normalizes once. The signed F2I conversion
// is made on the next absolute coordinate, not on the displacement.
pub(crate) fn direction(from: P, to: P, speed: u16) -> V {
    let scale = f64::from(speed) / from.distance_from_squared(to).sqrt().max(1.0);
    V::from_native(
        [to.x - from.x, to.y - from.y, to.z - from.z]
            .map(|d| NativeF64Bits::from_bits((f64::from(d) * scale).to_bits())),
    )
}

pub(super) fn straight(from: P, to: P, v: V) -> (P, bool) {
    let [x, y, z] = v.native().map(|n| f64::from_bits(n.bits()));
    let next = P::new(
        (f64::from(from.x) + x) as i32,
        (f64::from(from.y) + y) as i32,
        (f64::from(from.z) + z) as i32,
    );
    let distance = next.distance_from_squared(to);
    let step = next.distance_from_squared(from);
    let arrived =
        next.x / 256 == to.x / 256 && next.y / 256 == to.y / 256 && (next.z - to.z).abs() < 208;
    if !arrived && distance >= from.distance_from_squared(to) {
        return (from, true);
    }
    (next, arrived || distance <= step * 0.25)
}

// Integer path parametrization: the final tick always reaches the selected
// point. A vertical shot rises above the launcher and drops above the aim.
pub(crate) fn point(from: P, to: P, tick: u16, frames: u16, peak: i32, rise: u16) -> P {
    if tick >= frames {
        return to;
    }
    let n = i64::from(frames);
    let t = i64::from(tick);
    let lerp = |a: i32, b: i32| (i64::from(a) * (n - t) + i64::from(b) * t) / n;
    if peak < 0 {
        let height = -i64::from(peak);
        let top = i64::from(to.z) + height;
        let ascent = i64::from(rise).clamp(1, n - 1);
        if t < ascent {
            let speed = (height + ascent - 1) / ascent;
            return P::new(from.x, from.y, (i64::from(from.z) + speed * t) as i32);
        }
        // The first tick above the destination already includes gravity.
        let fall = t - ascent + 1;
        let steps = (n - ascent) * (n - ascent + 1);
        let gravity = (2 * height + steps / 2) / steps;
        let drop = if gravity > 0 {
            gravity * fall * (fall + 1) / 2
        } else {
            height * fall * (fall + 1) / steps
        };
        return P::new(to.x, to.y, (top - drop.min(height)) as i32);
    }
    P::new(
        lerp(from.x, to.x) as i32,
        lerp(from.y, to.y) as i32,
        (lerp(from.z, to.z) + 4 * i64::from(peak) * t * (n - t) / (n * n)) as i32,
    )
}

/// Advance by Euclidean distance. Do not snap an interceptor merely
/// because it is in the target's map cell at a different altitude.
pub(super) fn interceptor_step(from: P, aim: P, speed: u16) -> (P, bool) {
    let dist = from.distance_from_squared(aim).sqrt();
    if dist <= f64::from(speed) {
        return (aim, true);
    }
    let step = |a: i32, b: i32| a + (f64::from(b - a) * f64::from(speed) / dist).round() as i32;
    (
        P::new(
            step(from.x, aim.x),
            step(from.y, aim.y),
            step(from.z, aim.z),
        ),
        false,
    )
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    #[test]
    fn flight_direct_keeps_muzzle_and_fractional_heading() {
        let start = P::new(9825, 9600, 158);
        let end = P::new(10368, 9600, 0);
        let velocity = direction(start, end, 180);
        let a = straight(start, end, velocity);
        let b = straight(a.0, end, velocity);
        assert_eq!(a, (P::new(9997, 9600, 107), false));
        assert_eq!(b, (P::new(10169, 9600, 56), false));
        assert_eq!(straight(b.0, end, velocity), (P::new(10341, 9600, 5), true));
    }
    #[test]
    fn flight_interceptor_requires_spatial_contact() {
        let origin = P::new(200, 300, 20);
        let destination = P::new(200, 300, 900);
        let (p, hit) = interceptor_step(origin, destination, 350);
        assert!(!hit);
        assert_eq!(p.z, 370);
        assert_eq!(interceptor_step(p, destination, 530), (destination, true));
    }
    #[test]
    fn flight_arc_and_drop_reach_one_aim() {
        let start = P::new(200, 300, 80);
        let end = P::new(2200, 2000, 0);
        assert_eq!(point(start, end, 10, 20, 500, 0), P::new(1200, 1150, 540));
        assert_eq!(point(start, end, 9, 20, -500, 10).x, start.x);
        let muzzle = P::new(11223, 14243, 85);
        assert_eq!(point(muzzle, end, 47, 111, -12000, 48).z, 11835);
        assert_eq!(
            point(muzzle, end, 48, 111, -12000, 48),
            P::new(2200, 2000, 11994)
        );
        assert_eq!(point(muzzle, end, 49, 111, -12000, 48).z, 11982);
        for peak in [0, 500, -500] {
            assert_eq!(point(start, end, 20, 20, peak, 10), end);
        }
    }
}
