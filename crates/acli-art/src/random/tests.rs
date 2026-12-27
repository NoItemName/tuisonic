//! The shuffle bag, the generator and the hashes.

use std::collections::BTreeSet;

use super::*;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// Calls `next` and returns what is on stage afterwards.
fn step(picker: &mut Picker, rng: &mut Rng, list: &[String]) -> String {
    picker.next(rng, list.iter());
    picker.current.clone().unwrap()
}

#[test]
fn every_name_comes_up_once_before_any_repeats() {
    let list = names(&["a", "b", "c", "d", "e"]);
    let mut rng = Rng(7);
    let mut picker = Picker::default();
    for _round in 0..3 {
        let round: BTreeSet<String> = (0..list.len())
            .map(|_| step(&mut picker, &mut rng, &list))
            .collect();
        assert_eq!(
            round.len(),
            list.len(),
            "a round repeated a name: {round:?}"
        );
    }
}

#[test]
fn the_same_name_is_never_drawn_twice_in_a_row() {
    for seed in 1..50u64 {
        let list = names(&["a", "b", "c"]);
        let mut rng = Rng(seed);
        let mut picker = Picker::default();
        let mut last = None;
        for _ in 0..60 {
            let now = step(&mut picker, &mut rng, &list);
            assert_ne!(Some(&now), last.as_ref(), "seed {seed}");
            last = Some(now);
        }
    }
}

#[test]
fn two_names_alternate_without_repeating() {
    let list = names(&["a", "b"]);
    let mut rng = Rng(3);
    let mut picker = Picker::default();
    let mut last = step(&mut picker, &mut rng, &list);
    for _ in 0..20 {
        let next = step(&mut picker, &mut rng, &list);
        assert_ne!(next, last);
        last = next;
    }
}

#[test]
fn one_item_stays_on_stage() {
    let list = names(&["solo"]);
    let mut rng = Rng(9);
    let mut picker = Picker::default();
    for _ in 0..5 {
        assert_eq!(step(&mut picker, &mut rng, &list), "solo");
    }
}

#[test]
fn an_empty_library_leaves_nothing_on_stage() {
    let mut rng = Rng(5);
    let mut picker = Picker::default();
    picker.next(&mut rng, std::iter::empty());
    assert_eq!(picker.current, None);
}

#[test]
fn a_pinned_picker_does_not_move() {
    let list = names(&["a", "b", "c"]);
    let mut rng = Rng(11);
    let mut picker = Picker {
        current: Some("b".to_owned()),
        pinned: true,
        ..Picker::default()
    };
    for _ in 0..10 {
        picker.next(&mut rng, list.iter());
        assert_eq!(picker.current.as_deref(), Some("b"));
    }
}

#[test]
fn the_generator_keeps_moving() {
    let mut rng = Rng(1);
    let values: BTreeSet<usize> = (0..200).map(|_| rng.below(1000)).collect();
    assert!(values.len() > 150, "only {} values", values.len());
    assert!(values.iter().all(|&v| v < 1000));
}

#[test]
fn below_zero_is_treated_as_one() {
    let mut rng = Rng(13);
    assert_eq!(rng.below(0), 0);
}

#[test]
fn default_generator_is_seeded_and_odd() {
    let rng = Rng::default();
    assert_eq!(rng.0 & 1, 1);
}

#[test]
fn mix_scrambles_neighbours() {
    assert_eq!(mix(42), mix(42));
    assert_ne!(mix(42), mix(43));
    assert!((mix(1) ^ mix(2)).count_ones() > 10);
}

#[test]
fn unit_stays_in_range_and_varies() {
    let values: Vec<f32> = (0..500).map(|i| unit(i, 3)).collect();
    assert!(values.iter().all(|v| (0.0..1.0).contains(v)));
    let distinct: BTreeSet<u32> = values.iter().map(|v| v.to_bits()).collect();
    assert!(distinct.len() > 490);
    assert_eq!(unit(7, 2), unit(7, 2));
    assert_ne!(unit(7, 2), unit(7, 3));
}
