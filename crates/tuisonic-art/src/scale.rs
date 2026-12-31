//! Fractional resizing of pixel art and the cache of resized copies.
//!
//! Shrinking averages every source pixel by the area it covers, so no detail is
//! skipped. Growing picks the nearest pixel, to keep the edges crisp.

/// Source pixels under destination pixel `i` when `from` pixels become `to`,
/// each with the length it covers, in units of 1 / `to` of a source pixel. The
/// lengths add up to `from`.
fn covered(i: u32, from: u32, to: u32) -> impl Iterator<Item = (u32, u64)> {
    let (from, to) = (u64::from(from), u64::from(to.max(1)));
    let (start, end) = (u64::from(i) * from, (u64::from(i) + 1) * from);
    // Growing takes only the nearest pixel, with the whole weight.
    let (first, last) = if to > from {
        (start / to, start / to + 1)
    } else {
        (start / to, end.div_ceil(to))
    };
    (first..last).map(move |s| {
        let length = if to > from {
            from
        } else {
            end.min((s + 1) * to) - start.max(s * to)
        };
        (s as u32, length)
    })
}

/// Pixel `(x, y)` of an image of size `from` resized to size `to`. Alpha is on
/// or off: on when at least half of the area covered is opaque, and only the
/// opaque part gives the colour.
pub(crate) fn sample(
    (x, y): (u32, u32),
    from: (u32, u32),
    to: (u32, u32),
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> [u8; 4] {
    let (mut sum, mut opaque, mut total) = ([0u64; 3], 0u64, 0u64);
    for (sy, high) in covered(y, from.1, to.1) {
        for (sx, wide) in covered(x, from.0, to.0) {
            let p = pixel(sx, sy);
            let area = wide * high;
            total += area;
            if p[3] > 0 {
                opaque += area;
                for (s, v) in sum.iter_mut().zip(p) {
                    *s += u64::from(v) * area;
                }
            }
        }
    }
    if opaque == 0 || opaque * 2 < total {
        return [0; 4];
    }
    let [r, g, b] = sum.map(|s| (s / opaque) as u8);
    [r, g, b, 255]
}

/// The factor `k` when `to` is exactly `k` times `from` on both axes, with
/// `k` at least 1. Such sizes show every source pixel as a whole `k` × `k`
/// block.
pub(crate) fn integer_factor(from: (u32, u32), to: (u32, u32)) -> Option<u32> {
    if from.0 == 0 || from.1 == 0 {
        return None;
    }
    let k = to.0 / from.0;
    let whole = k >= 1 && k * from.0 == to.0 && k * from.1 == to.1 && to.1 / from.1 == k;
    whole.then_some(k)
}

/// Pixel `(x, y)` of an image enlarged by the whole factor `k` (see
/// [`integer_factor`]): the source pixel whose block contains it.
pub(crate) fn sample_nearest(
    (x, y): (u32, u32),
    k: u32,
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> [u8; 4] {
    pixel(x / k.max(1), y / k.max(1))
}

/// Like [`sample`], but takes the colour that covers most of the area instead
/// of mixing, so that small faces and outlines stay sharp. Ties go to the
/// darker colour, which is usually the outline or an eye.
pub(crate) fn sample_sharp(
    (x, y): (u32, u32),
    from: (u32, u32),
    to: (u32, u32),
    pixel: impl Fn(u32, u32) -> [u8; 4],
) -> [u8; 4] {
    // At most a few colours fall under one pixel.
    let mut colours: Vec<([u8; 4], u64)> = Vec::new();
    let (mut opaque, mut total) = (0u64, 0u64);
    for (sy, high) in covered(y, from.1, to.1) {
        for (sx, wide) in covered(x, from.0, to.0) {
            let p = pixel(sx, sy);
            let area = wide * high;
            total += area;
            if p[3] > 0 {
                opaque += area;
                match colours.iter_mut().find(|c| c.0 == p) {
                    Some(c) => c.1 += area,
                    None => colours.push((p, area)),
                }
            }
        }
    }
    if opaque == 0 || opaque * 2 < total {
        return [0; 4];
    }
    let light = |p: [u8; 4]| u32::from(p[0]) * 3 + u32::from(p[1]) * 6 + u32::from(p[2]);
    colours
        .into_iter()
        .max_by_key(|&(p, area)| (area, std::cmp::Reverse(light(p))))
        .map_or([0; 4], |(p, _)| [p[0], p[1], p[2], 255])
}

/// A few resized copies, the most recently used last.
#[derive(Debug)]
pub(crate) struct Cache<K, V> {
    items: Vec<(K, V)>,
}

impl<K, V> Default for Cache<K, V> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<K, V> Cache<K, V> {
    /// Enough for the sizes on screen at once, such as stage and preview.
    const LIMIT: usize = 4;

    /// The value whose key `matches`, made and stored when there is none.
    pub(crate) fn get(
        &mut self,
        matches: impl Fn(&K) -> bool,
        make: impl FnOnce() -> (K, V),
    ) -> &V {
        if let Some(i) = self.items.iter().position(|(k, _)| matches(k)) {
            self.items[i..].rotate_left(1);
        } else {
            if self.items.len() >= Self::LIMIT {
                self.items.remove(0);
            }
            self.items.push(make());
        }
        &self.items[self.items.len() - 1].1
    }
}

#[cfg(test)]
mod tests;
