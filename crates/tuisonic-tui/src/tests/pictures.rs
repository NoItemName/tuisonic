//! The stage as a picture, from the shell to the bytes for the terminal.

use std::io::Write;

use super::*;
use crate::{cover::Sink, picture::Pictures};

/// What was written to the terminal outside the frames.
#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Written {
    fn take(&self) -> String {
        let bytes = std::mem::take(&mut *self.0.lock().unwrap());
        String::from_utf8(bytes).unwrap()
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

fn pictured(motion: Motion) -> (Ui, Written) {
    let mut ui = Ui::unstarted(200, 50);
    let written = Written::default();
    ui.shell.graphics.sink = Sink(Box::new(written.clone()));
    ui.shell.scenery.pictures = Some(Pictures::new((10, 20)));
    ui.shell.state.motion = motion;
    ui.start();
    painted(&mut ui);
    (ui, written)
}

/// Waits for what is being encoded and draws it.
fn painted(ui: &mut Ui) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let busy = |ui: &Ui| {
        let pictures = ui.shell.scenery.pictures.as_ref().unwrap();
        pictures.busy() || pictures.has_ready() || pictures.stale()
    };
    ui.turn();
    while busy(ui) && ui.shell.state.motion == Motion::Off {
        assert!(Instant::now() < deadline, "never painted");
        std::thread::sleep(Duration::from_millis(1));
        ui.turn();
    }
}

fn placeholders(ui: &Ui) -> usize {
    let cells = ui.buffer().content.iter();
    cells
        .filter(|c| c.symbol().starts_with('\u{10EEEE}'))
        .count()
}

#[test]
fn a_still_stage_is_sent_once_between_sync_marks() {
    let (mut ui, written) = pictured(Motion::Off);
    let sent = written.take();
    assert!(sent.starts_with("\x1b[?2026h\x1b_Gq=2,a=t"), "{:.60}", sent);
    assert!(sent.ends_with("\x1b\\\x1b[?2026l"));
    // The stage has 144 - 36 - 2 columns and 43 - 2 rows.
    assert_eq!(placeholders(&ui), 106 * 41);
    ui.ms(2000);
    assert_eq!(written.take(), "", "nothing new to show");
}

#[test]
fn an_animated_stage_keeps_sending() {
    let (mut ui, written) = pictured(Motion::Full);
    for _ in 0..40 {
        ui.turn();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(written.take().matches("a=t").count() > 2);
}

#[test]
fn hiding_the_stage_and_leaving_free_the_picture() {
    let (mut ui, written) = pictured(Motion::Off);
    written.take();
    ui.keys("e");
    assert_eq!(placeholders(&ui), 0);
    assert_eq!(written.take().matches("a=d,d=I").count(), 1);
    ui.keys("e");
    painted(&mut ui);
    assert!(placeholders(&ui) > 0);
    assert!(written.take().contains("a=t"));
    ui.keys("b");
    painted(&mut ui);
    // Another size of the same picture takes the place of the last one.
    assert_eq!(placeholders(&ui), 200 * 47);
    assert!(written.take().contains("c=200,r=47"));
}

#[test]
fn popups_and_messages_take_the_place_of_the_picture() {
    let (mut ui, _) = pictured(Motion::Off);
    let all = placeholders(&ui);
    ui.keys("?");
    assert!(ui.screen().contains("Ayuda"));
    assert!(placeholders(&ui) < all);
    ui.keys("?");
    assert_eq!(placeholders(&ui), all);
    // The gallery shows a second picture over the first one.
    ui.keys("m");
    painted(&mut ui);
    let ids: std::collections::HashSet<_> = ui
        .buffer()
        .content
        .iter()
        .filter(|c| c.symbol().starts_with('\u{10EEEE}'))
        .map(|c| c.fg)
        .collect();
    assert_eq!(ids.len(), 2);
}

#[test]
fn a_resized_terminal_gets_everything_again() {
    let (mut ui, written) = pictured(Motion::Off);
    written.take();
    ui.send(Event::Resize(200, 50));
    painted(&mut ui);
    assert!(written.take().contains("a=t"));
}

#[test]
fn without_the_protocol_the_stage_is_blocks() {
    let mut ui = Ui::new(200, 50);
    ui.ms(500);
    assert_eq!(placeholders(&ui), 0);
    assert!(ui.screen().contains('▀'));
}

#[test]
fn the_character_sings_with_the_words_and_dances_without_them() {
    use tuisonic_domain::LyricLine;
    let mut ui = Ui::new(200, 50);
    ui.library.set().lyrics = Some(Lyrics {
        synced: true,
        lines: vec![LyricLine {
            at: Some(Duration::from_secs(20)),
            text: "verso".into(),
        }],
    });
    ui.play();
    ui.player.deck().status.position = Duration::from_secs(21);
    ui.keys("yy");
    assert_eq!(ui.shell.scenery.mood, Mood::Sing);
    ui.player.deck().status.position = Duration::from_secs(60);
    ui.ms(200);
    assert_eq!(ui.shell.scenery.mood, Mood::Dance);
    ui.player.deck().status.position = Duration::from_secs(21);
    ui.player.pause();
    ui.ms(200);
    assert_eq!(ui.shell.scenery.mood, Mood::Sleep);
}
