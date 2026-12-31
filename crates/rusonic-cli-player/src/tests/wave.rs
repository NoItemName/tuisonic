//! The waveform drawn as a seek bar.
use std::time::Duration;

use rusonic_cli_domain::{Player, Waveform};

use super::support::*;

fn whole(rig: &mut Rig, token: u64) -> std::sync::Arc<Waveform> {
    // Paused: a track that ends takes its waveform with it, and on a loaded
    // machine playback can outrun the analysis.
    rig.player.pause();
    rig.run_until("the whole waveform", |r| {
        r.player
            .waveform()
            .is_some_and(|w| w.token == token && w.known == w.peaks.len())
    });
    let wave = rig.player.waveform().expect("just seen");
    rig.player.resume();
    wave
}

/// Every bucket of a steady tone is at full height.
fn assert_full(w: &Waveform, upto: usize) {
    assert_eq!(w.peaks.len(), 1024);
    let low = w.peaks[..upto].iter().fold(1.0f32, |a, &b| a.min(b));
    let high = w.peaks.iter().fold(0.0f32, |a, &b| a.max(b));
    assert!(low > 0.8 && high <= 1.0, "{low}..{high}");
    assert!(w.peaks[w.known..].iter().all(|&p| p == 0.0));
}

#[test]
fn it_grows_with_the_download() {
    let server = Server::new();
    server.wall("mono.wav", 12000);
    let mut rig = Rig::with(8000, 1, ranged());
    assert!(rig.player.waveform().is_none());
    rig.player.play(server.track(1, "mono.wav"));
    rig.run_until("part of the waveform", |r| {
        r.player.waveform().is_some_and(|w| w.known > 300)
    });
    let part = rig.player.waveform().expect("just seen");
    assert!(part.known < 700, "{}", part.known);
    assert_full(&part, part.known);
    server.release();
    assert_full(&whole(&mut rig, 1), 1024);
}

#[test]
fn it_follows_the_audible_track_and_is_remembered() {
    let server = Server::new();
    let mut rig = Rig::with(8000, 1, ranged());
    rig.player.play(server.track(1, "mono.wav"));
    let first = whole(&mut rig, 1);
    server.wall("second.wav", 8000);
    rig.player.play(server.track(2, "second.wav"));
    rig.run_until("the old one to go", |r| {
        r.player.waveform().is_none_or(|w| w.token != 1)
    });
    rig.run_until("part of the second", |r| {
        r.player.waveform().is_some_and(|w| w.token == 2)
    });

    // Back to the first while the second is half analysed: served from memory.
    server.set_down(true);
    rig.player.play(server.track(1, "mono.wav"));
    rig.run_until("the remembered one", |r| {
        r.player.waveform().is_some_and(|w| w.token == 1)
    });
    assert_eq!(rig.player.waveform(), Some(first));
    server.release();
    // The cancelled analysis never takes over.
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(1));
        assert_eq!(rig.player.waveform().map(|w| w.token), Some(1));
    }
    rig.player.stop();
    wait_for("nothing to show", || rig.player.waveform().is_none());
}

#[test]
fn a_reload_after_losing_the_device_does_not_shrink_it() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    let done = whole(&mut rig, 1);
    server.script("mono.wav", [Fault::Stall(6000)]);
    rig.device.break_stream();
    wait_for("the second download", || {
        server.requests("mono.wav").len() == 2
    });
    for _ in 0..50 {
        rig.device.pull(64);
        std::thread::sleep(Duration::from_millis(1));
        assert_eq!(rig.player.waveform(), Some(done.clone()));
    }
}

/// The MP3 fixture without the frame that says how long it is.
fn headless_mp3() -> Vec<u8> {
    let bytes = fixture("tone.mp3");
    let tag = bytes
        .windows(4)
        .position(|w| w == b"Info" || w == b"Xing")
        .expect("info frame");
    let next = bytes[tag..]
        .windows(2)
        .position(|w| w[0] == 0xff && w[1] & 0xe0 == 0xe0)
        .expect("first audio frame");
    bytes[tag + next..].to_vec()
}

#[test]
fn without_a_known_length_it_appears_once_complete() {
    let server = Server::with_files(vec![("headless.mp3", headless_mp3())]);
    server.script("headless.mp3", [Fault::NoLengthStall(8000)]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "headless.mp3"));
    rig.until_heard(100);
    assert_eq!(rig.player.status().duration, None);
    assert!(rig.player.waveform().is_none());
    server.release();
    // Without the header the encoder's silence at both ends stays in.
    let w = whole(&mut rig, 1);
    assert_eq!(w.peaks.len(), 1024);
    assert!(w.peaks[100..900].iter().all(|&p| p > 0.8 && p <= 1.0));
    rig.until_event("Finished(1)");
}

#[test]
fn a_track_that_cannot_be_decoded_has_none() {
    let server = Server::with_files(vec![("noise.flac", vec![7; 5000])]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "noise.flac"));
    rig.until_event("Failed(1)");
    assert!(rig.player.waveform().is_none());
}

#[test]
fn a_seek_in_a_stream_of_unknown_length_and_duration_still_works() {
    let server = Server::with_files(vec![("headless.mp3", headless_mp3())]);
    server.script("headless.mp3", [Fault::NoLengthStall(10000)]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "headless.mp3"));
    rig.until_heard(3000);
    rig.seek_paused(Duration::from_millis(100));
    rig.heard.clear();
    rig.player.resume();
    server.release();
    rig.until_event("Finished(1)");
    // 1.5 s plus the untrimmed encoder silence, less what was skipped.
    assert!(
        (11000..12500).contains(&rig.heard.len()),
        "{}",
        rig.heard.len()
    );
}
