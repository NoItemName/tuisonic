use super::*;

const PLAYED: Color = Color::Red;
const REST: Color = Color::Blue;

fn drawn(width: u16, height: u16, wave: Option<&Waveform>, ratio: f64) -> Buffer {
    let area = Rect::new(0, 0, width, height);
    let mut buf = Buffer::empty(area);
    draw(&mut buf, area, wave, ratio, PLAYED, REST);
    buf
}

fn row(buf: &Buffer, y: u16) -> String {
    (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
}

fn wave(peaks: &[f32], known: usize) -> Waveform {
    Waveform {
        token: 1,
        peaks: peaks.to_vec(),
        known,
    }
}

#[test]
fn without_a_waveform_it_is_a_line_with_the_played_part_thick() {
    let buf = drawn(8, 2, None, 0.5);
    assert_eq!(row(&buf, 1), "━━━━────");
    assert_eq!(row(&buf, 0), "        ");
    assert_eq!((buf[(3, 1)].fg, buf[(4, 1)].fg), (PLAYED, REST));
    // An empty waveform is no waveform.
    assert_eq!(row(&drawn(4, 1, Some(&wave(&[], 0)), 1.0), 0), "━━━━");
}

#[test]
fn peaks_are_resampled_taking_the_loudest_of_each_column() {
    let w = wave(&[0.0, 1.0, 0.5, 0.25, 0.0, 0.0, 0.125, 0.0], 8);
    assert_eq!(row(&drawn(4, 1, Some(&w), 0.0), 0), "█▄▁▁");
    // More columns than peaks: each is repeated.
    let w = wave(&[1.0, 0.25], 2);
    assert_eq!(row(&drawn(6, 1, Some(&w), 0.0), 0), "███▂▂▂");
    // Two rows give twice the resolution; wild values are clamped.
    let w = wave(&[5.0, 0.5, -1.0, f32::NAN], 4);
    let buf = drawn(4, 2, Some(&w), 0.0);
    assert_eq!((row(&buf, 0), row(&buf, 1)), ("█   ".into(), "██▁▁".into()));
}

#[test]
fn the_part_not_analysed_yet_is_a_thin_line() {
    let w = wave(&[1.0; 8], 4);
    let buf = drawn(8, 1, Some(&w), 0.75);
    assert_eq!(row(&buf, 0), "████────");
    assert_eq!((buf[(5, 0)].fg, buf[(6, 0)].fg), (PLAYED, REST));
    // Claiming to know more than there is does no harm.
    assert_eq!(
        row(&drawn(4, 1, Some(&wave(&[1.0; 2], 99)), 0.0), 0),
        "████"
    );
}

#[test]
fn empty_areas() {
    let w = wave(&[1.0], 1);
    assert_eq!(drawn(0, 2, Some(&w), 0.5).area.width, 0);
    assert_eq!(drawn(3, 0, None, 0.5).area.height, 0);
}
