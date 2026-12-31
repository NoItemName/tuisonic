use super::*;
use crate::tests::Fake;
use rusonic_cli_domain::PlayState;

const COLOUR: Color = Color::Rgb(1, 2, 3);

fn player(rate: u32, tone: Option<(f32, f32)>) -> Fake {
    let player = Fake::default();
    {
        let mut deck = player.deck();
        deck.status.state = PlayState::Playing;
        deck.status.sample_rate = rate;
        deck.tone = tone;
    }
    player
}

fn heard(rate: u32, tone: (f32, f32)) -> Analyser {
    let player = player(rate, Some(tone));
    let mut analyser = Analyser::new();
    for _ in 0..10 {
        analyser.update(&player, rate, 0.033);
    }
    analyser
}

fn loudest(analyser: &Analyser) -> usize {
    let levels = analyser.levels.iter().enumerate();
    levels.max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0
}

/// The band a frequency belongs to.
fn band(hz: f32, rate: u32) -> usize {
    let top = 16_000.0_f32.min(rate as f32 / 2.0);
    ((hz / 40.0).ln() / (top / 40.0).ln() * BANDS as f32) as usize
}

#[test]
fn a_pure_tone_lights_its_band() {
    for rate in [22_050, 44_100, 96_000] {
        for hz in [200.0, 1000.0, 5000.0] {
            let analyser = heard(rate, (hz, 0.5));
            let got = loudest(&analyser);
            assert!(got.abs_diff(band(hz, rate)) <= 2, "{hz} at {rate}: {got}");
            assert!(analyser.levels[got] > 0.8);
            let far = (got + BANDS / 2) % BANDS;
            assert!(analyser.levels[far] < 0.2, "{hz} at {rate}");
        }
    }
}

#[test]
fn unusual_sample_rates_do_no_harm() {
    for rate in [0, 1, 60, 8000, 192_000, 384_000, u32::MAX] {
        let analyser = heard(rate, (100.0, 1.0));
        for v in analyser.levels.iter().chain(&analyser.peaks) {
            assert!(v.is_finite() && (0.0..=1.0).contains(v), "{rate}: {v}");
        }
    }
}

#[test]
fn a_kick_is_a_beat_at_any_sample_rate() {
    for rate in [44_100, 96_000, 192_000, 384_000] {
        let mut analyser = Analyser::new();
        let quiet = player(rate, None);
        // Beats cannot follow each other closely, nor open the song.
        for _ in 0..10 {
            analyser.update(&quiet, rate, 0.033);
        }
        assert!(!analyser.audio().beat);
        let kick = player(rate, Some((100.0, 0.9)));
        analyser.update(&kick, rate, 0.033);
        let audio = analyser.audio();
        assert!(audio.beat, "{rate}: {audio:?}");
        assert!(audio.bass > 0.9 && audio.treble < 0.1, "{rate}: {audio:?}");
        // Holding the note is not another beat.
        analyser.update(&kick, rate, 0.033);
        assert!(!analyser.audio().beat);
    }
}

#[test]
fn treble_and_level_follow_the_sound() {
    let high = heard(44_100, (8000.0, 0.5)).audio();
    assert!(high.treble > 0.9 && high.bass < 0.1, "{high:?}");
    assert!(high.level > 0.9);
    // Near silence is not blown up to full scale.
    let faint = heard(44_100, (100.0, 0.001)).audio();
    assert!(faint.level < 0.05 && !faint.beat, "{faint:?}");
}

#[test]
fn silence_decays_to_nothing() {
    let mut analyser = heard(44_100, (1000.0, 0.5));
    assert!(analyser.active());
    let quiet = player(44_100, None);
    let mut frames = 0;
    let mut last = f32::MAX;
    while analyser.active() {
        analyser.update(&quiet, 44_100, 0.05);
        let sum: f32 = analyser.peaks.iter().sum();
        assert!(sum < last);
        last = sum;
        frames += 1;
        assert!(frames <= 45, "still moving after two seconds");
    }
    assert!(analyser.levels.iter().all(|l| *l <= QUIET));
    assert_eq!(analyser.audio().level, 0.0);
}

fn drawn(analyser: &Analyser, width: u16, height: u16, mode: Viz) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    analyser.draw(&mut buf, area, mode, COLOUR, Color::White);
    buf
}

fn used(buf: &Buffer, x: u16) -> bool {
    (0..buf.area.height).any(|y| buf[(x, y)].symbol() != " " || buf[(x, y)].bg == COLOUR)
}

/// Every band at the same height.
fn flat(level: f32, peak: f32) -> Analyser {
    let mut analyser = Analyser::new();
    analyser.levels = [level; BANDS];
    analyser.peaks = [peak; BANDS];
    analyser
}

#[test]
fn bars_use_the_whole_width() {
    let analyser = flat(1.0, 1.0);
    for width in [1, 2, 12, 24, 89, 90, 91, 92, 96, 160, 300, 500] {
        for mode in [Viz::Spectrum, Viz::Mirror] {
            let buf = drawn(&analyser, width, 4, mode);
            assert!(used(&buf, 0) && used(&buf, width - 1), "{width} {mode:?}");
            // Never two empty columns in a row.
            for x in 1..width {
                assert!(used(&buf, x) || used(&buf, x - 1), "{width} {mode:?} {x}");
            }
        }
    }
}

#[test]
fn bar_heights_follow_the_levels() {
    let column =
        |buf: &Buffer| -> String { (0..buf.area.height).map(|y| buf[(0, y)].symbol()).collect() };
    let spectrum = |a: &Analyser| column(&drawn(a, 10, 4, Viz::Spectrum));
    assert_eq!(spectrum(&flat(1.0, 1.0)), "████");
    assert_eq!(spectrum(&flat(0.5, 0.5)), " ▁██");
    // The peak stays above the falling bar.
    assert_eq!(spectrum(&flat(0.25, 0.75)), "▁  █".to_string());
    assert_eq!(spectrum(&flat(0.0, 0.0)), "    ");
    // Mirrored: whole cells below as above, and the rest painted inverted.
    let buf = drawn(&flat(0.75, 1.0), 10, 4, Viz::Mirror);
    assert_eq!(column(&buf), "▄██▄");
    assert_eq!(buf[(0, 3)].bg, COLOUR);
    // One row cannot be mirrored.
    assert_eq!(column(&drawn(&flat(0.5, 0.5), 10, 1, Viz::Mirror)), "▄");
}

#[test]
fn empty_and_tiny_areas() {
    let analyser = heard(44_100, (440.0, 0.8));
    for mode in [Viz::Spectrum, Viz::Mirror, Viz::Scope, Viz::Off] {
        for (w, h) in [(0, 0), (0, 3), (3, 0), (1, 1), (2, 1), (1, 2)] {
            drawn(&analyser, w, h, mode);
        }
    }
    assert_eq!(
        drawn(&analyser, 8, 2, Viz::Off),
        drawn(&Analyser::new(), 8, 2, Viz::Off)
    );
}

#[test]
fn the_scope_draws_the_wave_and_a_flat_line_for_silence() {
    let dots = |buf: &Buffer, y| {
        (0..buf.area.width)
            .filter(|&x| !" \u{2800}".contains(buf[(x, y)].symbol()))
            .count()
    };
    let loud = drawn(&heard(44_100, (440.0, 0.9)), 40, 4, Viz::Scope);
    assert!((0..4).all(|y| dots(&loud, y) > 0));
    assert_eq!(loud, drawn(&heard(44_100, (440.0, 0.9)), 40, 4, Viz::Scope));
    let silent = drawn(&Analyser::new(), 40, 5, Viz::Scope);
    assert_eq!((0..5).map(|y| dots(&silent, y)).sum::<usize>(), 40);
}
