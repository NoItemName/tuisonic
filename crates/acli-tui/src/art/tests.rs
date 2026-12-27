use image::ImageFormat;

use super::*;

/// Contrast between two colours as defined by WCAG.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let luminance = |c: [u8; 3]| {
        let [r, g, b] = c.map(|v| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn encode(image: &RgbImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

fn plain(colour: [u8; 3]) -> Art {
    Art::new(RgbImage::from_pixel(32, 32, Rgb(colour)))
}

#[test]
fn the_accent_is_readable_on_the_background_whatever_the_cover() {
    let colours = [
        [0, 0, 0],
        [0, 0, 255],
        [0, 0, 90],
        [90, 0, 0],
        [40, 40, 40],
        [255, 255, 255],
        [17, 17, 27],
        [120, 0, 160],
    ];
    for colour in colours {
        let accent = plain(colour).accent.0;
        let ratio = contrast(accent, [17, 17, 27]);
        assert!(ratio >= 3.0, "{colour:?} gives {accent:?}: {ratio}");
    }
}

#[test]
fn the_accent_keeps_the_hue_of_the_colourful_part() {
    // Mostly grey with a red corner.
    let image = RgbImage::from_fn(64, 64, |x, y| {
        if x < 24 && y < 24 {
            Rgb([200, 20, 20])
        } else {
            Rgb([90, 90, 90])
        }
    });
    let [r, g, b] = Art::new(image).accent.0;
    assert!(r > g + 60 && r > b + 60, "{r} {g} {b}");
    assert_eq!(accent(&[]), Rgb([137, 180, 250]));
}

#[test]
fn jpeg_and_png_decode_and_rubbish_does_not() {
    let image = RgbImage::from_pixel(40, 40, Rgb([10, 200, 10]));
    for format in [ImageFormat::Png, ImageFormat::Jpeg] {
        let art = Art::decode(&encode(&image, format)).expect("decodes");
        assert_eq!(art.full.dimensions(), (40, 40));
        let p = art.full.get_pixel(20, 20).0;
        assert!(p[1] > 180 && p[0] < 40, "{p:?}");
    }
    let png = encode(&image, ImageFormat::Png);
    assert!(Art::decode(&png[..png.len() / 2]).is_none(), "cut short");
    assert!(Art::decode(b"<html>error</html>").is_none());
    assert!(Art::decode(&[]).is_none());
}

#[test]
fn big_pictures_are_shrunk_keeping_their_shape() {
    let image = RgbImage::from_pixel(1200, 600, Rgb([1, 2, 3]));
    let art = Art::decode(&encode(&image, ImageFormat::Png)).unwrap();
    assert_eq!(art.full.dimensions(), (SIDE, SIDE / 2));
}

#[test]
fn the_pattern_is_the_same_for_an_album_and_differs_between_albums() {
    let pixels = |seed| Art::pattern(seed).full.as_raw().clone();
    assert_eq!(pixels("a:1"), pixels("a:1"));
    assert_ne!(pixels("a:1"), pixels("a:2"));
    let art = Art::pattern("a:1");
    let (w, _) = art.full.dimensions();
    for x in 0..w {
        assert_eq!(
            art.full.get_pixel(x, 100),
            art.full.get_pixel(w - 1 - x, 100)
        );
    }
}

#[test]
fn half_blocks_fill_a_centred_square() {
    let area = Rect::new(2, 1, 20, 5);
    let mut buf = Buffer::empty(Rect::new(0, 0, 30, 10));
    let mut art = plain([200, 0, 0]);
    art.draw(&mut buf, area);
    let drawn: Vec<(u16, u16)> = buf
        .area
        .positions()
        .filter(|p| buf[*p].symbol() == "▀")
        .map(|p| (p.x, p.y))
        .collect();
    assert_eq!(drawn.len(), 10 * 5);
    assert_eq!(drawn.first(), Some(&(7, 1)));
    assert_eq!(drawn.last(), Some(&(16, 5)));
    assert_eq!(buf[(7, 1)].fg, Color::Rgb(200, 0, 0));
    // A new size is resized again; a tiny or clipped one is harmless.
    art.draw(&mut buf, Rect::new(0, 0, 8, 4));
    assert_eq!(buf[(0, 0)].symbol(), "▀");
    let mut small = Buffer::empty(Rect::new(0, 0, 3, 3));
    art.draw(&mut small, Rect::new(0, 0, 3, 3));
    assert_eq!(small, Buffer::empty(Rect::new(0, 0, 3, 3)));
    art.draw(&mut small, Rect::new(0, 0, 10, 10));
    assert_eq!(small[(2, 2)].symbol(), "▀");
}

#[test]
fn the_cache_drops_the_least_recently_used() {
    let mut cache = Cache::default();
    for i in 0..CAPACITY {
        cache.put(i.to_string(), Some(plain([1, 1, 1])));
    }
    assert!(cache.get("0").is_some(), "now the most recent");
    cache.put("new".into(), None);
    assert!(cache.contains("0") && cache.contains("new"));
    assert!(!cache.contains("1"));
    assert!(cache.get("new").is_none(), "still being fetched");
    assert!(cache.get("1").is_none());
    // Putting a key again does not take two places.
    cache.put("new".into(), Some(plain([2, 2, 2])));
    assert!(cache.contains("2") && cache.get("new").is_some());
}
