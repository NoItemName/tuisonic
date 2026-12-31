use super::*;

fn graphics(protocol: ProtocolType) -> Graphics {
    let mut picker = Picker::halfblocks();
    picker.set_protocol_type(protocol);
    Graphics::new(Some(picker))
}

/// Draws one frame and says how many pictures it sent to the terminal.
fn frame(graphics: &mut Graphics, art: &mut Art, area: Rect) -> usize {
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 20));
    graphics.draw(&mut buf, "k", art, area);
    let cells = buf.content.iter();
    cells.filter(|c| c.symbol().contains("a=T")).count()
}

fn encode(graphics: &mut Graphics) {
    let (key, size, protocol) = graphics.job().expect("asked").run();
    graphics.done(&key, size, protocol);
}

#[test]
fn a_cover_is_encoded_and_sent_once_per_size() {
    let mut graphics = graphics(ProtocolType::Kitty);
    let mut art = Art::pattern("x");
    let (small, big) = (Rect::new(0, 0, 10, 5), Rect::new(0, 0, 20, 10));
    // Half blocks while encoding, asked for only once.
    assert_eq!(frame(&mut graphics, &mut art, small), 0);
    assert_eq!(graphics.shown, None);
    encode(&mut graphics);
    assert_eq!(frame(&mut graphics, &mut art, small), 1);
    assert_eq!(frame(&mut graphics, &mut art, small), 0);
    assert_eq!(graphics.shown, Some(("k".into(), small)));
    assert!(graphics.job().is_none());
    assert_eq!(frame(&mut graphics, &mut art, big), 0);
    encode(&mut graphics);
    assert_eq!(frame(&mut graphics, &mut art, big), 1);
    assert_eq!(frame(&mut graphics, &mut art, small), 0);
}

#[test]
fn a_failed_encoding_keeps_the_half_blocks() {
    let mut graphics = graphics(ProtocolType::Kitty);
    let mut art = Art::pattern("x");
    let area = Rect::new(0, 0, 10, 5);
    frame(&mut graphics, &mut art, area);
    let job = graphics.job().unwrap();
    graphics.done(&job.key, job.size, None);
    // A late answer for something already forgotten changes nothing.
    graphics.done("other", job.size, None);
    let mut buf = Buffer::empty(area);
    graphics.draw(&mut buf, "k", &mut art, area);
    assert_eq!(buf[(0, 0)].symbol(), "▀");
    assert!(graphics.job().is_none(), "not tried again");
}

#[test]
fn nothing_is_asked_for_an_empty_area() {
    let mut graphics = graphics(ProtocolType::Kitty);
    frame(&mut graphics, &mut Art::pattern("x"), Rect::new(0, 0, 0, 5));
    assert!(graphics.job().is_none());
}

#[test]
fn the_shape_of_the_cells_and_the_protocol_matter() {
    assert!(!graphics(ProtocolType::Kitty).needs_clear());
    assert!(graphics(ProtocolType::Sixel).needs_clear());
    assert!(graphics(ProtocolType::Iterm2).needs_clear());
    assert!(!Graphics::default().needs_clear());
    // Cells of 10×20 pixels.
    assert_eq!(graphics(ProtocolType::Kitty).rows(15), 8);
    assert_eq!(Graphics::default().rows(15), 7);
}

#[test]
fn image_ids_are_read_from_the_transmission() {
    assert_eq!(sent_id("\x1b_Gq=2,i=77,a=T,U=1;AAAA"), Some(77));
    assert_eq!(sent_id("▀"), None);
}
