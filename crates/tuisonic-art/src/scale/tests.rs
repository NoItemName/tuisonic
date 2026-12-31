//! Area averaging, nearest neighbour growth and the cache.

use super::*;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const CLEAR: [u8; 4] = [0; 4];

#[test]
fn covered_lengths_add_up_to_the_source_length() {
    for (from, to) in [(90, 47), (90, 90), (160, 84), (3, 2)] {
        for i in 0..to {
            let total: u64 = covered(i, from, to).map(|(_, l)| l).sum();
            assert_eq!(total, u64::from(from), "{i} of {from} to {to}");
        }
    }
}

#[test]
fn shrinking_by_a_fraction_weighs_pixels_by_area() {
    // Three pixels to two: the middle one is split between both.
    let pixel = |x, _| [RED, GREEN, RED][x as usize];
    assert_eq!(sample((0, 0), (3, 1), (2, 1), pixel), [170, 85, 0, 255]);
    assert_eq!(sample((1, 0), (3, 1), (2, 1), pixel), [170, 85, 0, 255]);
}

#[test]
fn growing_takes_the_nearest_pixel_without_mixing() {
    let pixel = |x, _| [RED, GREEN][x as usize];
    let row: Vec<_> = (0..3)
        .map(|x| sample((x, 0), (2, 1), (3, 1), pixel))
        .collect();
    assert_eq!(row, [RED, RED, GREEN]);
}

#[test]
fn clear_pixels_give_no_colour_and_mostly_clear_areas_stay_clear() {
    let three = |x, y| if x == 1 && y == 1 { CLEAR } else { RED };
    assert_eq!(sample((0, 0), (2, 2), (1, 1), three), RED);
    let one = |x, y| if x == 0 && y == 0 { RED } else { CLEAR };
    assert_eq!(sample((0, 0), (2, 2), (1, 1), one), CLEAR);
}

#[test]
fn sharp_sampling_keeps_the_colour_that_covers_most() {
    let pixel = |x, _| [RED, GREEN, RED][x as usize];
    assert_eq!(sample_sharp((0, 0), (3, 1), (2, 1), pixel), RED);
    // Half and half: the darker one, red, wins.
    assert_eq!(sample_sharp((0, 0), (2, 1), (1, 1), pixel), RED);
    let clear = |_, _| CLEAR;
    assert_eq!(sample_sharp((0, 0), (2, 1), (1, 1), clear), CLEAR);
}

#[test]
fn whole_factors_need_the_same_multiple_on_both_axes() {
    assert_eq!(integer_factor((2, 2), (6, 6)), Some(3));
    assert_eq!(integer_factor((3, 4), (3, 4)), Some(1));
    assert_eq!(integer_factor((2, 2), (6, 4)), None, "uneven");
    assert_eq!(integer_factor((2, 2), (5, 5)), None, "not a multiple");
    assert_eq!(integer_factor((4, 4), (2, 2)), None, "shrinking");
    assert_eq!(integer_factor((4, 4), (0, 0)), None, "nothing left");
}

#[test]
fn whole_growth_turns_every_pixel_into_an_exact_block() {
    // Two by two to four by four: each source pixel fills a 2 × 2 block.
    let pixel = |x, y| [[RED, GREEN], [CLEAR, RED]][y as usize][x as usize];
    let k = integer_factor((2, 2), (4, 4)).unwrap();
    for y in 0..4 {
        for x in 0..4 {
            let got = sample_nearest((x, y), k, pixel);
            assert_eq!(got, pixel(x / 2, y / 2), "{x},{y}");
        }
    }
    // Sharp sampling agrees on whole factors, so the blocks stay exact there too.
    for y in 0..4 {
        for x in 0..4 {
            let sharp = sample_sharp((x, y), (2, 2), (4, 4), pixel);
            assert_eq!(sharp, pixel(x / 2, y / 2), "{x},{y}");
        }
    }
}

#[test]
fn fractional_growth_keeps_the_dominant_colour_of_each_area() {
    // Three to four is not whole. Growing takes the source pixel where each
    // destination pixel starts, so the green one shows at columns 2 only.
    let pixel = |x, _| [RED, GREEN, RED][x as usize];
    assert_eq!(integer_factor((3, 1), (4, 1)), None);
    let row: Vec<_> = (0..4)
        .map(|x| sample_sharp((x, 0), (3, 1), (4, 1), pixel))
        .collect();
    assert_eq!(row, [RED, RED, GREEN, RED]);
}

#[test]
fn the_cache_makes_each_value_once_and_forgets_the_oldest() {
    let mut cache = Cache::<u32, u32>::default();
    let mut made = 0;
    let mut get = |cache: &mut Cache<u32, u32>, key: u32| {
        let value = *cache.get(
            |&k| k == key,
            || {
                made += 1;
                (key, key * 10)
            },
        );
        assert_eq!(value, key * 10);
        made
    };
    assert_eq!(get(&mut cache, 1), 1);
    assert_eq!(get(&mut cache, 1), 1, "kept");
    for key in 2..=4 {
        get(&mut cache, key);
    }
    assert_eq!(get(&mut cache, 1), 4, "still there");
    assert_eq!(get(&mut cache, 5), 5);
    assert_eq!(get(&mut cache, 1), 5, "used lately, so kept");
    assert_eq!(get(&mut cache, 2), 6, "the oldest one went");
}
