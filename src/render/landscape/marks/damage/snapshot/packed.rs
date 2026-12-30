//! Only a texel with two or more independent lifetimes needs a stack.
//! Store a count for each texel, then separate channel runs in layer order.
//! Adjacent samples usually share a deadline and many zero channels. Avoid
//! cloning a tree of vectors or writing JSON field names for every layer.
use super::super::strata::{MAX_LAYERS, Piles};
use super::{BASE64, Engine, Layer, PIXELS, Result, encode, ensure, lcw};

const WIDTH: usize = 12; // Ink, film, little-endian deadline.
const MAX_BYTES: usize = PIXELS * (1 + WIDTH * MAX_LAYERS);

pub(super) fn pack(piles: &Piles) -> String {
    if piles.is_empty() {
        return String::new();
    }
    let n = piles.values().map(Vec::len).sum::<usize>();
    let mut data = vec![0; PIXELS + n * WIDTH];
    let (counts, dst) = data.split_at_mut(PIXELS);
    let mut depth = 0;
    for (&slot, layers) in piles {
        counts[usize::from(slot)] = layers.len() as u8;
        depth = depth.max(layers.len());
    }
    let mut i = 0;
    for level in 0..depth {
        for layer in piles.values().filter_map(|g| g.get(level)) {
            let channels = layer
                .ink
                .into_iter()
                .chain(layer.film)
                .chain(layer.until.to_le_bytes());
            for (c, byte) in channels.enumerate() {
                dst[c * n + i] = byte;
            }
            i += 1;
        }
    }
    encode(&data)
}

pub(super) fn unpack(text: &str) -> Result<Piles> {
    if text.is_empty() {
        return Ok(Piles::new());
    }
    ensure!(text.len() <= MAX_BYTES * 2, "oversized surface overlap");
    let bytes = BASE64.decode(text)?;
    let data = lcw::decompress_chunks(&bytes, MAX_BYTES)?;
    ensure!(data.len() >= PIXELS, "truncated surface overlap");
    let (counts, src) = data.split_at(PIXELS);
    let mut n = 0;
    let mut depth = 0;
    for count in counts.iter().copied().map(usize::from) {
        ensure!(
            count == 0 || (2..=MAX_LAYERS).contains(&count),
            "bad surface layer count"
        );
        n += count;
        depth = depth.max(count);
    }
    ensure!(n != 0 && src.len() == n * WIDTH, "bad surface overlap size");
    let mut piles: Piles = counts
        .iter()
        .enumerate()
        .filter(|(_, count)| **count != 0)
        .map(|(id, &count)| (id as u16, vec![Layer::default(); usize::from(count)]))
        .collect();
    let mut i = 0;
    for level in 0..depth {
        for layer in piles.values_mut().filter_map(|g| g.get_mut(level)) {
            let field = |base: usize| std::array::from_fn(|c| src[(base + c) * n + i]);
            *layer = Layer {
                ink: field(0),
                film: field(4),
                until: u32::from_le_bytes(field(8)),
            };
            ensure!(!layer.empty(), "empty surface layer");
            i += 1;
        }
    }
    ensure!(
        piles
            .values()
            .all(|g| g.iter().filter(|v| !v.timed()).count() <= 2),
        "invalid surface overlap"
    );
    Ok(piles)
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    fn stamp(t: u32) -> Layer {
        Layer {
            ink: [4, t as u8, 85, 106],
            film: [93, 0, 255, (t >> 8) as u8],
            until: t,
        }
    }

    #[test]
    fn sparse_and_full_stacks_round_trip_without_crossing_texels() {
        assert!(pack(&Piles::new()).is_empty());
        assert!(unpack("").unwrap().is_empty());
        let mut piles = Piles::from([
            (0, vec![stamp(0), stamp(58), stamp(u32::MAX)]),
            (PIXELS as u16 - 1, vec![stamp(4000), stamp(u32::MAX - 1)]),
        ]);
        assert_eq!(unpack(&pack(&piles)).unwrap(), piles);
        for i in 0..PIXELS as u16 {
            let start = 1_000_000_000 + u32::from(i) * 193;
            piles.insert(
                i,
                (0..MAX_LAYERS as u32)
                    .map(|j| stamp(start + j * 31))
                    .collect(),
            );
        }
        let compact = pack(&piles);
        assert!(compact.len() < PIXELS * MAX_LAYERS * 10);
        assert_eq!(unpack(&compact).unwrap(), piles);
        for (&slot, group) in &mut piles {
            group.truncate(2 + slot as usize % (MAX_LAYERS - 1));
        }
        assert_eq!(unpack(&pack(&piles)).unwrap(), piles);
    }

    #[test]
    fn malformed_overlap_data_is_bounded_and_rejected() {
        assert!(unpack("~").is_err());
        assert!(unpack(&"A".repeat(MAX_BYTES * 2 + 1)).is_err());
        assert!(unpack(&encode(&[0; PIXELS - 1])).is_err());
        assert!(unpack(&encode(&vec![0; MAX_BYTES + 1])).is_err());
        let mut bytes = vec![0; PIXELS + WIDTH * 2];
        for n in [0, 1, 2, 3, MAX_LAYERS as u8 + 1] {
            bytes[0] = n;
            assert!(unpack(&encode(&bytes)).is_err());
        }
        let mut layers = Piles::from([(3, vec![stamp(5), stamp(7)])]);
        assert!(unpack(&pack(&layers)).is_ok());
        layers.insert(9, vec![stamp(8), Layer::default()]);
        assert!(unpack(&pack(&layers)).is_err());
    }
}
