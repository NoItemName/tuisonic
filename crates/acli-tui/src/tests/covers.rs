use std::io::Write;

use ratatui_image::picker::{Picker, ProtocolType};

use super::*;

/// Songs 1 and 2 share an album cover, song 3 has its own, song 4 none.
fn covered(width: u16, height: u16, protocol: Option<ProtocolType>) -> (Ui, Written) {
    let mut ui = Ui::unstarted(width, height);
    {
        let mut c = ui.library.set();
        c.songs = (1..=4).map(song).collect();
        for (song, cover) in c.songs.iter_mut().zip(["a", "a", "b"]) {
            song.cover = Some(CoverId(cover.into()));
        }
        c.covers.insert("a".into(), png(64, [200, 30, 30]));
        c.covers.insert("b".into(), png(64, [30, 200, 30]));
    }
    let written = Written::default();
    let picker = protocol.map(|p| {
        let mut picker = Picker::halfblocks();
        picker.set_protocol_type(p);
        picker
    });
    ui.shell.graphics = cover::Graphics::new(picker);
    ui.shell.graphics.sink = cover::Sink(Box::new(written.clone()));
    ui.start();
    ui.play();
    ui.settle();
    (ui, written)
}

/// What was written to the terminal outside the frames.
#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Written {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn next(ui: &mut Ui) {
    ui.keys("n");
    ui.settle();
}

/// The accent of the cover on screen, taken from the focused border.
fn accent(ui: &Ui) -> ratatui::style::Color {
    ui.buffer()[ui.find("╭ ● ")].fg
}

/// Transmissions of pictures in the frame on screen.
fn transmissions(ui: &Ui) -> usize {
    let cells = ui.buffer().content.iter();
    cells.filter(|c| c.symbol().contains("a=T")).count()
}

#[test]
fn the_cover_is_fetched_once_and_colours_the_interface() {
    let (mut ui, _) = covered(160, 45, None);
    assert_eq!(ui.library.asked("cover a"), 1);
    let red = accent(&ui);
    assert!(ui.text_in(ui.shell.hits.now).contains('▀'));
    next(&mut ui);
    assert_eq!(ui.library.asked("cover"), 1, "same album, same picture");
    assert_eq!(accent(&ui), red);
    next(&mut ui);
    assert_eq!(ui.library.asked("cover b"), 1);
    assert_ne!(accent(&ui), red);
    // A song without cover gets a pattern, with no request.
    next(&mut ui);
    assert_eq!(ui.library.asked("cover"), 2);
    assert!(ui.text_in(ui.shell.hits.now).contains('▀'));
}

#[test]
fn a_broken_or_missing_cover_falls_back_to_the_pattern() {
    for bytes in [Some(b"not a picture".to_vec()), None] {
        let mut ui = Ui::unstarted(160, 45);
        {
            let mut c = ui.library.set();
            c.songs = vec![Song {
                cover: Some(CoverId("x".into())),
                ..song(1)
            }];
            if let Some(bytes) = bytes {
                c.covers.insert("x".into(), bytes);
            }
        }
        ui.start();
        ui.play();
        ui.settle();
        assert_eq!(ui.library.asked("cover x"), 1);
        assert!(
            ui.text_in(ui.shell.hits.now).contains('▀'),
            "{}",
            ui.screen()
        );
    }
}

#[test]
fn a_note_stands_in_while_the_cover_arrives() {
    let (mut ui, _) = covered(160, 45, None);
    ui.shell.covers.put("c:a".into(), None);
    ui.send(Event::Resize(160, 45));
    assert!(
        ui.text_in(ui.shell.hits.now).contains('♪'),
        "{}",
        ui.screen()
    );
}

#[test]
fn hiding_the_cover_removes_it() {
    let (mut ui, _) = covered(160, 45, None);
    ui.keys("c");
    assert!(!ui.text_in(ui.shell.hits.now).contains('▀'));
}

#[test]
fn an_overlay_over_the_cover_hides_it() {
    let (mut ui, _) = covered(160, 45, Some(ProtocolType::Kitty));
    assert!(ui.shell.graphics.shown.is_some());
    for (open, close) in [("?", "?"), ("m", "m")] {
        ui.keys(open);
        assert_eq!(ui.shell.graphics.shown, None, "{open}");
        ui.keys(close);
        assert!(ui.shell.graphics.shown.is_some());
    }
}

#[test]
fn messages_stay_clear_of_the_cover() {
    for (w, h) in [(96, 15), (96, 32), (160, 45)] {
        let (mut ui, _) = covered(w, h, Some(ProtocolType::Kitty));
        for _ in 0..3 {
            ui.shell
                .dispatch(Msg::Notice("un mensaje muy largo ".repeat(20)));
        }
        ui.send(Event::Resize(w, h));
        assert!(ui.screen().contains("mensaje"));
        let (_, cover) = ui.shell.graphics.shown.clone().expect("drawn");
        for y in cover.top()..cover.bottom() {
            assert!(!ui.line(y).contains("mensaje"), "{w}x{h}\n{}", ui.screen());
        }
    }
}

#[test]
fn each_cover_and_size_is_sent_once() {
    let (mut ui, written) = covered(160, 45, Some(ProtocolType::Kitty));
    let (_, small) = ui.shell.graphics.shown.clone().expect("drawn");
    // Later frames only refer to the picture.
    ui.ms(500);
    assert_eq!(transmissions(&ui), 0);
    ui.keys("V");
    ui.settle();
    let (_, big) = ui.shell.graphics.shown.clone().expect("drawn");
    assert!(big.width > small.width);
    ui.keys("V");
    ui.settle();
    assert_eq!(ui.shell.graphics.shown.as_ref().unwrap().1, small);
    assert_eq!(written.text(), "", "nothing freed yet");
    // More pictures than are kept: the oldest ones are freed.
    for (w, h) in [(150, 40), (140, 35), (130, 30), (120, 28)] {
        ui.terminal.backend_mut().resize(w, h);
        ui.send(Event::Resize(w, h));
        ui.keys("V");
        ui.settle();
        ui.keys("V");
        ui.settle();
    }
    assert!(
        written.text().contains("_Gq=2,a=d,d=I,i="),
        "{:?}",
        written.text()
    );
}

#[test]
fn leaving_frees_the_pictures_in_the_terminal() {
    let (mut ui, written) = covered(160, 45, Some(ProtocolType::Kitty));
    ui.shell.graphics.clear();
    assert_eq!(written.text().matches("a=d").count(), 1);
}

#[test]
fn the_cover_never_touches_the_stage() {
    for (w, h) in [(160, 45), (140, 40), (100, 32), (96, 32), (100, 30)] {
        let (mut ui, _) = covered(w, h, Some(ProtocolType::Kitty));
        let (_, cover) = ui.shell.graphics.shown.clone().expect("drawn");
        assert!(cover.intersection(ui.shell.hits.now) == cover, "{w}x{h}");
        if h >= 32 {
            let stage = ui.find("╭ Escenario");
            assert!(cover.x >= stage.x && !cover.is_empty());
            let right = (stage.x..w)
                .find(|&x| ui.buffer()[(x, stage.y)].symbol() == "╮")
                .unwrap();
            assert!(
                cover.x > right,
                "{w}x{h}: {cover:?} and stage up to {right}"
            );
        }
        ui.keys("V");
        ui.settle();
        let (_, cover) = ui.shell.graphics.shown.clone().expect("drawn");
        let frame = ui.find("● Reproduciendo");
        let right = (frame.x..w)
            .find(|&x| ui.buffer()[(x, frame.y)].symbol() == "╮")
            .unwrap();
        assert!(
            cover.right() <= right && cover.y > frame.y,
            "{w}x{h}: {cover:?}"
        );
    }
}

#[test]
fn sixel_repaints_everything_when_the_picture_goes() {
    let (mut ui, written) = covered(160, 45, Some(ProtocolType::Sixel));
    assert!(ui.shell.graphics.shown.is_some());
    ui.keys("?");
    assert_eq!(ui.shell.graphics.shown, None);
    assert!(ui.screen().contains("Ayuda"), "drawn again after clearing");
    assert!(ui.shell.hits.list.width > 0);
    assert_eq!(written.text(), "");
}
