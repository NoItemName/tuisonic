//! Seeking, cuts and the waveform of streams transcoded on the fly.
use std::time::Duration;

use rusonic_cli_domain::{Format, PlayState, Player, Track, Transcode};

use super::support::*;

const PARAM: &str = "offsetSeconds";

/// A server holding the `steps` files and what it sends for an offset of 2 s.
fn live() -> Server {
    let extra = ["opus", "ogg", "mp3"].iter().flat_map(|e| {
        let whole = (format!("steps.{e}"), fixture(&format!("steps.{e}")));
        let rest = (format!("steps.{e}@2"), fixture(&format!("steps_2.{e}")));
        [whole, rest]
    });
    let extra: Vec<(String, Vec<u8>)> = extra.collect();
    let extra = extra.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    let server = Server::with_files(extra);
    server.go_live();
    server
}

fn track(server: &Server, token: u64, format: Format, offset: bool) -> Track {
    let name = format!("steps.{}", format.name());
    Track {
        transcode: Some(Transcode {
            format,
            offset_param: offset.then_some(PARAM),
        }),
        duration: Some(Duration::from_secs(4)),
        ..server.track(token, &name)
    }
}

const RATE: u32 = 48000;

fn secs(s: f64) -> usize {
    (s * f64::from(RATE)) as usize
}

/// The tone at `at` seconds of what was heard from the seek on.
fn tone(heard: &[f32], at: f64) -> f64 {
    frequency(&heard[secs(at)..secs(at + 0.3)], RATE)
}

/// Seeks to 2.5 s while the first stream has only its start, and returns what
/// is heard from there to the end.
fn seek_ahead(server: &Server, rig: &mut Rig, track: Track) -> Vec<f32> {
    server.script(
        &format!("steps.{}", track.suffix.clone().unwrap_or_default()),
        [Fault::Stall(6000)],
    );
    rig.player.play(track);
    rig.until_event("Started(1)");
    rig.seek_paused(Duration::from_millis(2500));
    rig.heard.clear();
    rig.player.resume();
    rig.until_heard(secs(0.1));
    let position = rig.player.status().position;
    assert!(position >= Duration::from_millis(2500), "{position:?}");
    assert!(position < Duration::from_millis(3000), "{position:?}");
    rig.until_event("Finished(1)");
    rig.heard.clone()
}

#[test]
fn a_seek_reopens_the_stream_at_the_offset() {
    for format in [Format::Opus, Format::Ogg, Format::Mp3] {
        let server = live();
        let mut rig = Rig::new(RATE, 1);
        let track = track(&server, 1, format, true);
        let name = format!("steps.{}", format.name());
        let heard = seek_ahead(&server, &mut rig, track);
        assert_eq!(server.requests(&format!("{name}@2")).len(), 1, "{name}");
        // 2.5 to 3 s is at 700 Hz, then 900 Hz to the end.
        assert!((tone(&heard, 0.1) - 700.0).abs() < 10.0, "{name}");
        assert!((tone(&heard, 0.8) - 900.0).abs() < 10.0, "{name}");
        let off = heard.len().abs_diff(secs(1.5));
        assert!(off < secs(0.06), "{name}: {} frames", heard.len());
    }
}

#[test]
fn a_transcoded_stream_can_start_partway() {
    for offset in [true, false] {
        let server = live();
        let mut rig = Rig::new(RATE, 1);
        rig.player.play(track(&server, 1, Format::Opus, offset));
        rig.player.seek(Duration::from_millis(2500));
        rig.until_event("Finished(1)");
        assert!((tone(&rig.heard, 0.1) - 700.0).abs() < 10.0, "{offset}");
        let off = rig.heard.len().abs_diff(secs(1.5));
        assert!(off < secs(0.06), "{offset}: {} frames", rig.heard.len());
    }
}

#[test]
fn without_an_offset_parameter_it_reads_up_to_the_target() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    server.script("steps.opus", [Fault::Stall(6000)]);
    rig.player.play(track(&server, 1, Format::Opus, false));
    rig.until_event("Started(1)");
    rig.seek_paused(Duration::from_millis(2500));
    // The data is not there yet: nothing is played, and no position made up.
    rig.heard.clear();
    rig.player.resume();
    rig.until_state(PlayState::Loading);
    assert_eq!(rig.player.status().position, Duration::from_millis(2500));
    server.release();
    rig.until_event("Finished(1)");
    assert_eq!(server.requests("steps.opus").len(), 1);
    assert!((tone(&rig.heard, 0.1) - 700.0).abs() < 10.0);
    assert_eq!(rig.heard.len(), secs(1.5));
}

#[test]
fn what_is_already_downloaded_is_not_asked_for_again() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    rig.player.play(track(&server, 1, Format::Opus, true));
    // Paused: a track that ends takes its waveform with it.
    rig.player.pause();
    rig.run_until("the waveform", |r| {
        r.player
            .waveform()
            .is_some_and(|w| w.known == w.peaks.len())
    });
    for (to, hertz) in [(3.2, 900.0), (1.2, 500.0), (0.2, 300.0)] {
        rig.seek_paused(Duration::from_secs_f64(to));
        rig.heard.clear();
        rig.player.resume();
        rig.until_heard(secs(0.4));
        assert!((tone(&rig.heard, 0.05) - hertz).abs() < 10.0, "at {to}");
    }
    assert_eq!(server.requests("steps.opus").len(), 1);
    assert!(server.requests("steps.opus@2").is_empty());
}

#[test]
fn several_seeks_in_a_row_end_on_the_last_one() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    server.script("steps.opus", [Fault::Stall(6000)]);
    // This request never answers in time: the next seek must cut it short.
    server.script("steps.opus@2", [Fault::Refuse]);
    rig.player.play(track(&server, 1, Format::Opus, true));
    rig.until_event("Started(1)");
    rig.player.pause();
    for to in [2.0, 3.0, 2.2, 2.5] {
        rig.player.seek(Duration::from_secs_f64(to));
    }
    rig.seek_paused(Duration::from_millis(2500));
    rig.heard.clear();
    rig.player.resume();
    rig.until_event("Finished(1)");
    assert!((tone(&rig.heard, 0.1) - 700.0).abs() < 10.0);
    assert_eq!(rig.log(), ["Started(1)", "Finished(1)"]);
}

#[test]
fn changing_track_while_reopening_drops_the_old_one() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    server.script("steps.opus", [Fault::Stall(6000)]);
    server.script("steps.opus@2", [Fault::Stall(10)]);
    rig.player.play(track(&server, 1, Format::Opus, true));
    rig.until_event("Started(1)");
    rig.player.seek(Duration::from_millis(2500));
    wait_for("the reopening", || {
        !server.requests("steps.opus@2").is_empty()
    });
    rig.player.play(server.track(2, "tone.opus"));
    rig.until_event("Finished(2)");
    assert_eq!(rig.log(), ["Started(1)", "Started(2)", "Finished(2)"]);
}

#[test]
fn a_cut_stream_goes_on_where_it_stopped() {
    for offset in [true, false] {
        let server = live();
        let mut rig = Rig::new(RATE, 1);
        // Between 2 and 3 of the 4 seconds arrive before the cut.
        let whole = fixture("steps.opus").len();
        server.script("steps.opus", [Fault::Drop(whole * 7 / 10)]);
        rig.player.play(track(&server, 1, Format::Opus, offset));
        rig.until_event("Finished(1)");
        assert_eq!(rig.log(), ["Started(1)", "Finished(1)"], "{offset}");
        let requests = server.requests(if offset { "steps.opus@2" } else { "steps.opus" });
        assert_eq!(requests.len(), if offset { 1 } else { 2 });
        // Never a byte range: a transcoder has none to give.
        assert!(server.requests("steps.opus").iter().all(Option::is_none));
        let off = rig.heard.len().abs_diff(secs(4.0));
        assert!(off < secs(0.06), "{offset}: {} frames", rig.heard.len());
        for (at, hertz) in [(0.3, 300.0), (1.3, 500.0), (2.3, 700.0), (3.3, 900.0)] {
            assert!((tone(&rig.heard, at) - hertz).abs() < 10.0, "{offset} {at}");
        }
    }
}

#[test]
fn a_reopening_that_fails_is_reported() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    server.script("steps.opus", [Fault::Stall(6000)]);
    server.script("steps.opus@2", [Fault::Status(404)]);
    rig.player.play(track(&server, 1, Format::Opus, true));
    rig.until_event("Started(1)");
    rig.player.seek(Duration::from_millis(2500));
    rig.until_event("Failed(1)");
    assert_eq!(rig.failures().len(), 1);
}

#[test]
fn a_stream_that_is_not_what_was_asked_for_gets_no_offset() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    // Past the Vorbis headers, short of the target.
    server.script("steps.ogg", [Fault::Stall(7000)]);
    // Opus was asked for, Vorbis came: the server did not transcode.
    let track = Track {
        transcode: Some(Transcode {
            format: Format::Opus,
            offset_param: Some(PARAM),
        }),
        duration: Some(Duration::from_secs(4)),
        ..server.track(1, "steps.ogg")
    };
    rig.player.play(track);
    rig.until_event("Started(1)");
    rig.seek_paused(Duration::from_millis(2500));
    server.release();
    rig.heard.clear();
    rig.player.resume();
    rig.until_event("Finished(1)");
    assert!(server.requests("steps.ogg@2").is_empty());
    assert!((tone(&rig.heard, 0.1) - 700.0).abs() < 10.0);
}

#[test]
fn transcoded_tracks_join_without_a_gap() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    rig.player.play(track(&server, 1, Format::Opus, true));
    rig.player
        .prepare_next(Some(track(&server, 2, Format::Opus, true)));
    rig.until_event("Finished(2)");
    assert_eq!(rig.heard.len(), secs(8.0));
    assert!((tone(&rig.heard, 4.3) - 300.0).abs() < 10.0);
}

#[test]
fn the_waveform_covers_the_whole_track_after_a_seek() {
    let server = live();
    let mut rig = Rig::new(RATE, 1);
    server.script("steps.opus", [Fault::Stall(6000)]);
    rig.player.play(track(&server, 1, Format::Opus, true));
    rig.until_event("Started(1)");
    rig.seek_paused(Duration::from_millis(2500));
    server.release();
    rig.run_until("the waveform", |r| {
        r.player
            .waveform()
            .is_some_and(|w| w.known == w.peaks.len())
    });
    let wave = rig.player.waveform().expect("waveform");
    // The same level from start to end.
    assert!(wave.peaks.iter().all(|&p| p > 0.5), "{:?}", wave.peaks);
    assert_eq!(rig.player.status().duration, Some(Duration::from_secs(4)));
}

#[test]
fn it_plays_before_the_rest_arrives_when_the_length_is_announced() {
    for format in [Format::Opus, Format::Ogg, Format::Mp3] {
        let server = live();
        let mut rig = Rig::new(RATE, 1);
        let name = format!("steps.{}", format.name());
        server.script(&name, [Fault::SizedStall(9000)]);
        rig.player.play(track(&server, 1, format, false));
        // The rest is held back until this much was heard.
        rig.until_heard(secs(0.3));
        server.release();
        rig.until_event("Finished(1)");
        let off = rig.heard.len().abs_diff(secs(4.0));
        assert!(off < secs(0.06), "{name}: {} frames", rig.heard.len());
    }
}
