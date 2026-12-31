use super::*;

use flate2::read::ZlibDecoder;
use std::io::Read;

const CELL: (u32, u32) = (10, 20);

/// What a terminal reads in a transmission: the keys, the pixels and, once
/// they are all there, where they go.
struct Sent {
    keys: String,
    raw: Vec<u8>,
    placement: String,
}

fn read(text: &str) -> Sent {
    let mut keys = String::new();
    let mut data = String::new();
    let mut commands: Vec<&str> = text.split_terminator("\x1b\\").collect();
    let placement = commands.pop().unwrap().strip_prefix("\x1b_G").unwrap();
    for (i, command) in commands.iter().enumerate() {
        let command = command.strip_prefix("\x1b_G").expect("a command");
        let (head, body) = command.split_once(';').unwrap();
        assert!(body.len() <= CHUNK && body.len().is_multiple_of(4));
        let more = head.ends_with("m=1");
        assert_eq!(more, i + 1 < commands.len(), "only the last one ends");
        if i == 0 {
            keys = head.into();
        } else {
            assert_eq!(head, format!("q=2,m={}", u8::from(more)));
        }
        data.push_str(body);
    }
    let packed = STANDARD.decode(data).unwrap();
    let mut raw = Vec::new();
    ZlibDecoder::new(&packed[..]).read_to_end(&mut raw).unwrap();
    Sent {
        keys,
        raw,
        placement: placement.into(),
    }
}

fn encoded(pictures: &mut Pictures) -> Encoded {
    let mut jobs = pictures.jobs();
    assert_eq!(jobs.len(), 1, "one frame to encode");
    jobs.remove(0).run()
}

/// A picture where every pixel has a colour of its own.
fn pixels(width: u32, height: u32, seed: u8) -> Vec<[u8; 4]> {
    (0..width * height)
        .map(|i| [i as u8, (i >> 8) as u8, seed, 255])
        .collect()
}

fn picture(pixels: &[[u8; 4]], width: u32, scale: u32) -> Picture<'_> {
    Picture {
        width,
        height: pixels.len() as u32 / width,
        scale,
        pixels,
    }
}

const AREA: Rect = Rect::new(1, 1, 7, 3);

/// Draws a frame and returns what was written and the cells.
fn frame(pictures: &mut Pictures, pixels: &[[u8; 4]], now: u64) -> (String, Buffer) {
    let now = Duration::from_millis(now);
    let mut out = Vec::new();
    let mut buf = Buffer::empty(Rect::new(0, 0, 9, 5));
    pictures.send(&mut out).unwrap();
    pictures.draw(&mut buf, AREA, &picture(pixels, 10, 7), now);
    pictures.settle(&mut buf);
    pictures.sweep(&mut out);
    (String::from_utf8(out).unwrap(), buf)
}

#[test]
fn every_pixel_becomes_a_block_of_the_same_size() {
    // 7×3 cells are 70×60 pixels: ten columns of seven, and eight rows and
    // part of another one.
    let art = pixels(10, 9, 0);
    let mut pictures = Pictures::new(CELL);
    frame(&mut pictures, &art, 0);
    let sent = read(&encoded(&mut pictures).text);
    let id = pictures.surfaces[0].id;
    let keys = format!("q=2,a=t,i={id},f=24,o=z,s=70,v=60,m=0");
    assert_eq!(sent.keys, keys);
    let placement = format!("q=2,a=p,U=1,i={id},p=1,c=7,r=3");
    assert_eq!(sent.placement, placement);
    assert_eq!(sent.raw.len(), 70 * 60 * 3);
    for y in 0..60 {
        for x in 0..70 {
            let at = (y * 70 + x) * 3;
            assert_eq!(sent.raw[at..at + 3], art[y / 7 * 10 + x / 7][..3]);
        }
    }
}

#[test]
fn clear_pixels_travel_with_their_alpha() {
    let mut art = pixels(10, 9, 0);
    art[0] = [0; 4];
    let mut pictures = Pictures::new(CELL);
    frame(&mut pictures, &art, 0);
    let sent = read(&encoded(&mut pictures).text);
    assert!(sent.keys.contains("f=32"), "{}", sent.keys);
    assert_eq!(sent.raw.len(), 70 * 60 * 4);
    assert_eq!(sent.raw[..4], [0; 4]);
    assert_eq!(sent.raw[28..32], [1, 0, 0, 255]);
}

#[test]
fn a_long_picture_is_sent_in_pieces() {
    let noise: Vec<[u8; 4]> = (0..90_000u32)
        .map(|i| {
            let [a, b, c, _] = i.wrapping_mul(0x9e37_79b1).to_le_bytes();
            [a, b, c, 255]
        })
        .collect();
    let frame = Frame {
        size: Size::new(30, 15),
        cell: CELL,
        width: 300,
        scale: 1,
        pixels: noise,
    };
    let text = transmission(9, &frame).unwrap();
    assert!(text.matches("\x1b_G").count() > 2);
    assert_eq!(read(&text).raw.len(), 300 * 300 * 3);
}

#[test]
fn cells_stand_in_until_the_picture_is_there() {
    let art = pixels(10, 9, 0);
    let mut pictures = Pictures::new(CELL);
    let (sent, buf) = frame(&mut pictures, &art, 0);
    assert_eq!(sent, "");
    assert_eq!(buf[(1, 1)].symbol(), "▀");
    assert!(pictures.busy());
    let encoded = encoded(&mut pictures);
    pictures.done(encoded);
    assert!(pictures.has_ready() && !pictures.busy());

    let (sent, buf) = frame(&mut pictures, &art, 50);
    assert_eq!(read(&sent).raw.len(), 70 * 60 * 3);
    let id = pictures.surfaces[0].id;
    let [_, r, g, b] = id.to_be_bytes();
    // Row and column of each cell, and the id as its colour.
    for (at, row, column) in [((1, 1), 0, 0), ((7, 3), 2, 6)] {
        let cell = &buf[at];
        let symbol = [PLACEHOLDER, DIACRITICS[row], DIACRITICS[column]];
        assert_eq!(cell.symbol(), symbol.iter().collect::<String>());
        assert_eq!(cell.fg, Color::Rgb(r, g, b));
    }
    assert_eq!(buf[(0, 0)].symbol(), " ", "outside the area");
}

#[test]
fn the_same_frame_is_not_sent_again_and_cells_do_not_change() {
    let mut pictures = Pictures::new(CELL);
    let art = pixels(10, 9, 0);
    frame(&mut pictures, &art, 0);
    let first = encoded(&mut pictures);
    pictures.done(first);
    let (_, before) = frame(&mut pictures, &art, 50);
    let (sent, _) = frame(&mut pictures, &art, 100);
    assert_eq!(sent, "");
    assert!(pictures.jobs().is_empty() && !pictures.stale());
    // Another one reaches the terminal without touching a cell.
    let other = pixels(10, 9, 200);
    frame(&mut pictures, &other, 10_000);
    let second = encoded(&mut pictures);
    pictures.done(second);
    let (sent, after) = frame(&mut pictures, &other, 10_050);
    assert!(sent.contains("a=t"));
    assert_eq!(before, after);
}

#[test]
fn frames_wait_for_the_one_on_its_way_and_for_the_rate() {
    let mut pictures = Pictures::new(CELL);
    frame(&mut pictures, &pixels(10, 9, 0), 0);
    let first = Encoded {
        text: "x".repeat(RATE as usize),
        took: Duration::ZERO,
        ..encoded(&mut pictures)
    };
    frame(&mut pictures, &pixels(10, 9, 1), 50);
    assert!(pictures.jobs().is_empty() && pictures.stale());
    // One second's worth of bytes: nothing more for a second.
    pictures.done(first);
    frame(&mut pictures, &pixels(10, 9, 2), 900);
    assert!(pictures.jobs().is_empty() && pictures.stale());
    frame(&mut pictures, &pixels(10, 9, 3), 2000);
    assert_eq!(pictures.jobs().len(), 1);
    assert!(!pictures.stale());
}

#[test]
fn a_picture_out_of_sight_is_freed_once() {
    let mut pictures = Pictures::new(CELL);
    let art = pixels(10, 9, 0);
    frame(&mut pictures, &art, 0);
    let first = encoded(&mut pictures);
    pictures.done(first);
    frame(&mut pictures, &art, 50);
    let mut out = Vec::new();
    for _ in 0..2 {
        pictures.send(&mut out).unwrap();
        pictures.sweep(&mut out);
    }
    pictures.clear(&mut out);
    let id = pictures.surfaces[0].id;
    let freed = format!("\x1b_Gq=2,a=d,d=I,i={id}\x1b\\");
    assert_eq!(String::from_utf8(out).unwrap(), freed);
}

#[test]
fn a_frame_that_comes_too_late_is_dropped() {
    let mut pictures = Pictures::new(CELL);
    frame(&mut pictures, &pixels(10, 9, 0), 0);
    let late = encoded(&mut pictures);
    pictures.send(&mut Vec::new()).unwrap();
    pictures.sweep(&mut Vec::new());
    pictures.done(late);
    assert!(!pictures.has_ready() && !pictures.busy());
}

#[test]
fn what_is_written_over_the_picture_takes_its_colour() {
    let art = vec![[90, 30, 10, 255]; 90];
    let mut pictures = Pictures::new(CELL);
    frame(&mut pictures, &art, 0);
    let first = encoded(&mut pictures);
    pictures.done(first);
    let mut buf = Buffer::empty(Rect::new(0, 0, 9, 5));
    pictures.send(&mut Vec::new()).unwrap();
    pictures.draw(&mut buf, AREA, &picture(&art, 10, 7), Duration::ZERO);
    buf[(2, 2)].set_char('a').set_fg(Color::White);
    pictures.settle(&mut buf);
    assert_eq!(buf[(2, 2)].bg, Color::Rgb(90, 30, 10));
    assert_eq!(buf[(3, 2)].bg, Color::Reset, "hidden by the picture");
}

#[test]
fn two_pictures_fit_on_screen_and_no_more() {
    let art = pixels(10, 9, 0);
    let mut pictures = Pictures::new(CELL);
    let mut buf = Buffer::empty(Rect::new(0, 0, 9, 5));
    for _ in 0..2 {
        assert!(pictures.takes(AREA));
        pictures.draw(&mut buf, AREA, &picture(&art, 10, 7), Duration::ZERO);
    }
    assert!(!pictures.takes(AREA));
    let ids: Vec<u32> = pictures.jobs().iter().map(|j| j.id).collect();
    assert_ne!(ids[0], ids[1]);
    let pictures = Pictures::new(CELL);
    assert!(!pictures.takes(Rect::new(0, 0, 298, 5)), "no such column");
    assert!(!pictures.takes(Rect::ZERO));
}

#[test]
fn the_size_of_the_cells_comes_from_the_window() {
    // 100×45 cells of 10×20, with some pixels to spare.
    assert_eq!(cell_size((100, 45), (1005, 911), CELL), Some(CELL));
    // With margins of ten pixels all around.
    assert_eq!(cell_size((100, 45), (1020, 920), CELL), Some(CELL));
    // A larger font: the shape tells between 25 and 26 rows of pixels.
    assert_eq!(cell_size((80, 20), (965, 523), CELL), Some((12, 25)));
    assert_eq!(cell_size((100, 45), (0, 0), CELL), None);
    assert_eq!(cell_size((0, 0), (1000, 900), CELL), None);
}

#[test]
fn every_frame_of_the_stage_gets_through() {
    let mut pictures = Pictures::new(CELL);
    let mut sent = 0;
    for i in 0..20 {
        let (out, _) = frame(&mut pictures, &pixels(10, 9, i as u8), i * 50);
        sent += usize::from(out.contains("a=t"));
        for job in pictures.jobs() {
            // As for a real one of 100 KB.
            let text = "a=t".repeat(33_000);
            let took = Duration::from_millis(4);
            pictures.done(Encoded {
                text,
                took,
                ..job.run()
            });
        }
    }
    assert_eq!(sent, 19);
}
