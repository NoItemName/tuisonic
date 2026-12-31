//! Downloads against a server that misbehaves.
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use rusonic_cli_domain::{PlayState, Player};

use super::support::*;
use crate::Tuning;
use crate::http::{Http, Source};

/// Plays `mono.wav` through the faults and checks that every sample arrived once.
fn recovers(server: &Server, tuning: Tuning) {
    let mut rig = Rig::with(8000, 1, tuning);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Started(1)", "Finished(1)"]);
    assert_eq!(rig.heard, wav_samples("mono.wav"));
}

#[test]
fn a_dropped_connection_resumes_where_it_was() {
    let server = Server::new();
    server.script("mono.wav", [Fault::Drop(5000), Fault::Drop(7000)]);
    recovers(&server, tuning());
    assert_eq!(server.requests("mono.wav"), [None, Some(5000), Some(12000)]);
}

#[test]
fn refusals_and_server_errors_are_retried() {
    let server = Server::new();
    server.script(
        "mono.wav",
        [
            Fault::Refuse,
            Fault::Status(503),
            Fault::Drop(3000),
            Fault::Refuse,
            Fault::Status(500),
            Fault::Refuse,
        ],
    );
    recovers(&server, tuning());
    let requests = server.requests("mono.wav");
    assert_eq!(requests.len(), 7);
    assert_eq!(requests[6], Some(3000));
}

#[test]
fn an_outage_shorter_than_the_patience_is_survived() {
    let server = Server::new();
    server.script("mono.wav", [Fault::Drop(6000)]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    server.set_down(true);
    wait_for("a refused request", || {
        !server.requests("mono.wav").is_empty()
    });
    server.set_down(false);
    rig.until_event("Finished(1)");
    assert_eq!(rig.heard, wav_samples("mono.wav"));
}

#[test]
fn a_stalled_response_is_abandoned_and_resumed() {
    let server = Server::new();
    server.script("mono.wav", [Fault::Stall(6000)]);
    // The limit also covers the wait for the response headers. A loopback server
    // on a loaded machine can miss a few hundred milliseconds, which shows up
    // as an extra request; this is the one deadline here that cannot be a
    // condition, being what is tested.
    let tuning = Tuning {
        stall: Duration::from_secs(2),
        ..tuning()
    };
    recovers(&server, tuning);
    assert_eq!(server.requests("mono.wav"), [None, Some(6000)]);
}

#[test]
fn a_server_that_ignores_ranges_is_read_from_the_start() {
    let server = Server::new();
    server.script(
        "mono.wav",
        [Fault::Drop(8000), Fault::IgnoreRange, Fault::Status(503)],
    );
    recovers(&server, tuning());
    assert_eq!(server.requests("mono.wav"), [None, Some(8000)]);
}

#[test]
fn a_cut_answer_ignoring_ranges_does_not_lose_data() {
    let server = Server::new();
    server.script(
        "mono.wav",
        [Fault::Drop(8000), Fault::IgnoreRange, Fault::Drop(2000)],
    );
    recovers(&server, tuning());
}

#[test]
fn a_reply_without_a_length_plays_whole() {
    for name in ["mono.wav", "mono.flac"] {
        let server = Server::new();
        server.script(name, [Fault::NoLength]);
        let mut rig = Rig::new(8000, 1);
        rig.player.play(server.track(1, name));
        rig.until_event("Finished(1)");
        assert_eq!(rig.heard, wav_samples("mono.wav"), "{name}");
    }
}

/// Plays `name` and returns the message it fails with.
fn failure(server: &Server, name: &str, tuning: Tuning) -> String {
    let mut rig = Rig::with(8000, 1, tuning);
    rig.player.play(server.track(1, name));
    rig.until_event("Failed(1)");
    rig.until_state(PlayState::Stopped);
    assert!(!rig.log().contains(&"Finished(1)".to_owned()));
    rig.failures().remove(0)
}

#[test]
fn fatal_answers_fail_with_a_message_and_without_retrying() {
    let cases = [
        (Fault::Status(404), "HTTP 404"),
        (Fault::Status(401), "HTTP 401"),
        (
            Fault::Document(
                "text/xml; charset=utf-8",
                r#"<subsonic-response status="failed"><error code="70" message="Song not found"/></subsonic-response>"#,
            ),
            "refused the stream: Song not found",
        ),
        (
            Fault::Document(
                "application/json",
                r#"{"subsonic-response":{"error":{"code":40,"message":"Wrong password"}}}"#,
            ),
            "refused the stream: Wrong password",
        ),
        (
            Fault::Document("text/html", "<html>portal</html>"),
            "the server refused the stream",
        ),
    ];
    for (fault, want) in cases {
        let server = Server::new();
        server.script("mono.wav", [fault]);
        let message = failure(&server, "mono.wav", tuning());
        assert!(message.contains(want), "{message}");
        assert_eq!(server.requests("mono.wav").len(), 1);
    }
}

#[test]
fn a_file_that_changes_or_a_wrong_range_stops_the_track() {
    for (fault, want) in [
        (Fault::Grown(10), "changed on the server"),
        (Fault::WrongRange, "wrong byte range"),
    ] {
        let server = Server::new();
        server.script("mono.wav", [Fault::Drop(6000), fault]);
        let mut rig = Rig::new(8000, 1);
        rig.player.play(server.track(1, "mono.wav"));
        rig.until_event("Failed(1)");
        assert!(rig.failures()[0].contains(want), "{:?}", rig.failures());
        // What arrived before the fault was played, and nothing made up after it.
        let good = wav_samples("mono.wav");
        assert!(rig.heard.len() < 3100 && good.starts_with(&rig.heard));
    }
}

#[test]
fn garbage_fails_instead_of_playing() {
    let server = Server::with_files(vec![("noise.flac", vec![7; 5000])]);
    let message = failure(&server, "noise.flac", tuning());
    assert!(message.starts_with("cannot decode"), "{message}");
}

#[test]
fn running_out_of_patience_fails_the_track_and_the_player_stays_usable() {
    let tuning = Tuning {
        patience: Duration::from_millis(150),
        ..tuning()
    };
    // Before any answer, and in the middle of the track.
    for cut in [None, Some(6000)] {
        let server = Server::new();
        match cut {
            // Refusals for longer than the patience lasts, scripted up front:
            // taking the server down after the cut could lose to the retry.
            Some(n) => {
                let refusals = std::iter::repeat_n(Fault::Refuse, 10_000);
                server.script("mono.wav", std::iter::once(Fault::Drop(n)).chain(refusals));
            }
            None => server.set_down(true),
        }
        let mut rig = Rig::with(8000, 1, tuning);
        rig.player.play(server.track(1, "mono.wav"));
        rig.until_event("Failed(1)");
        let message = rig.failures().remove(0);
        assert!(message.contains("network error"), "{message}");

        server.set_down(false);
        rig.heard.clear();
        rig.player.play(server.track(2, "second.wav"));
        rig.until_event("Finished(2)");
        assert_eq!(rig.heard, wav_samples("second.wav"));
    }
}

#[test]
fn a_failed_track_can_be_sought_to_try_again() {
    let server = Server::new();
    server.wall("mono.wav", 14000);
    let tuning = Tuning {
        patience: Duration::from_millis(400),
        ..ranged()
    };
    let mut rig = Rig::with(8000, 1, tuning);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_heard(1000);
    // Patience runs out while what did arrive is still queued.
    rig.player.pause();
    rig.wait_events(2);
    server.release();
    rig.seek_paused(Duration::from_millis(500));
    rig.heard.clear();
    rig.player.resume();
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Started(1)", "Failed(1)", "Finished(1)"]);
    assert_eq!(rig.heard, wav_samples("mono.wav")[4000..]);
}

#[test]
fn a_seek_during_an_outage_is_applied_at_once() {
    // Not FLAC: after a seek its parser reads further ahead than these files are long.
    for name in ["mono.wav", "tone.mp3"] {
        let server = Server::new();
        // Most of the file, then nothing.
        server.wall(name, fixture(name).len() * 6 / 10);
        let mut rig = Rig::with(8000, 1, ranged());
        rig.player.play(server.track(1, name));
        // Wait for enough sound before the download runs dry: how much plays
        // before that depends on thread timing, and the comparison needs 3000.
        rig.until_heard(3000);
        rig.run_until("the download to run dry", |r| {
            r.player.status().state == PlayState::Loading
        });
        let first = rig.heard.clone();
        rig.seek_paused(Duration::from_millis(125));
        rig.heard.clear();
        rig.player.resume();
        let begin = Instant::now();
        rig.until_heard(2000);
        assert!(
            begin.elapsed() < Duration::from_secs(5),
            "{name}: waited for the network"
        );
        // The same as the first time round; the resampler needs a moment.
        let error = rms_error(&rig.heard[200..], &first[1200..3000]);
        assert!(error < 0.02, "{name}: rms error {error}");
        server.release();
        rig.until_event("Finished(1)");
        assert_eq!(rig.log(), ["Started(1)", "Finished(1)"], "{name}");
        if name != "tone.mp3" {
            assert_eq!(rig.heard, wav_samples("mono.wav")[1000..], "{name}");
        }
    }
}

#[test]
fn seeks_past_the_downloaded_part_wait_and_land_when_it_returns() {
    // Ogg needs the whole of such a short file before it starts, so not here.
    for name in ["mono.wav", "mono.flac", "tone.mp3"] {
        let server = Server::new();
        // FLAC needs a longer read ahead before its first frame.
        let tenths = if name.ends_with(".flac") { 9 } else { 6 };
        server.wall(name, fixture(name).len() * tenths / 10);
        let rate = 8000;
        let mut rig = Rig::with(rate, 1, ranged());
        rig.player.play(server.track(1, name));
        rig.until_heard(1000);
        // Two seeks into the void, the second interrupting the first.
        rig.seek_paused(Duration::from_millis(1400));
        rig.seek_paused(Duration::from_millis(1250));
        rig.heard.clear();
        rig.player.resume();
        server.release();
        rig.until_event("Finished(1)");
        assert_eq!(rig.log(), ["Started(1)", "Finished(1)"], "{name}");
        assert!(
            rig.heard.len().abs_diff(2000) <= 2,
            "{name}: {} frames",
            rig.heard.len()
        );
    }
}

fn open(server: &Server, name: &str, tuning: Tuning) -> Source {
    let http = Http::new(&tuning).expect("client");
    let cancel = Arc::new(AtomicBool::new(false));
    Source::open(http, server.url(name), cancel, true, None)
        .expect("open")
        .0
}

#[test]
fn a_far_jump_is_requested_and_the_gap_filled_later() {
    let body: Vec<u8> = (0..900_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let server = Server::with_files(vec![("big.bin", body.clone())]);
    server.script("big.bin", [Fault::Stall(1000)]);
    let mut source = open(&server, "big.bin", tuning());
    let progress = source.progress();
    let mut buf = [0; 100];

    source.seek(SeekFrom::End(-1000)).expect("seek");
    let tap = source.tap();
    let waiting = std::thread::spawn(move || {
        source.read_exact(&mut buf).expect("read the tail");
        (source, buf)
    });
    // The stalled response only notices the jump once it moves again, and if
    // it moves before the reader asks, it just sends the whole file. Asked
    // early enough, the jump is already a second request.
    wait_for("the jump", || {
        tap.jumping() || server.requests("big.bin").len() >= 2
    });
    server.release();
    let (mut source, buf) = waiting.join().expect("reader");
    assert_eq!(buf[..], body[899_000..899_100]);
    wait_for("the whole file", || progress.local_fraction() == 1.0);
    assert!(server.requests("big.bin").len() >= 2);

    source.seek(SeekFrom::Start(0)).expect("seek");
    let mut all = Vec::new();
    source.read_to_end(&mut all).expect("read all");
    assert_eq!(all, body);
    assert_eq!(source.seek(SeekFrom::Current(-1)).expect("seek"), 899_999);
    assert!(source.seek(SeekFrom::Current(-2_000_000)).is_err());
}

#[test]
fn dropping_a_source_ends_its_download() {
    for fault in [Fault::Stall(10), Fault::Refuse] {
        let server = Server::new();
        let endless = matches!(fault, Fault::Refuse);
        if endless {
            server.set_down(true);
            let tuning = Tuning {
                patience: Duration::from_secs(60),
                backoff: Duration::from_secs(60),
                ..tuning()
            };
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            let http = Http::new(&tuning).expect("client");
            let url = server.url("mono.wav");
            let opening =
                std::thread::spawn(move || Source::open(http, url, flag, true, None).map(|_| ()));
            wait_for("a request", || !server.requests("mono.wav").is_empty());
            let begin = Instant::now();
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
            assert!(opening.join().expect("opener").is_err());
            assert!(begin.elapsed() < Duration::from_secs(1));
            continue;
        }
        server.script("mono.wav", [fault]);
        // The stalled read gives up after the stall limit and sees nobody cares.
        let source = open(
            &server,
            "mono.wav",
            Tuning {
                stall: Duration::from_millis(200),
                ..tuning()
            },
        );
        let tap = source.tap();
        assert!(tap.holders() > 1);
        drop(source);
        wait_for("the download thread", || tap.holders() == 1);
        assert_eq!(server.requests("mono.wav").len(), 1);
    }
}

#[test]
fn a_secondary_reader_stops_when_told_or_when_nothing_more_can_come() {
    let server = Server::new();
    server.script("mono.wav", [Fault::Stall(100)]);
    let source = open(&server, "mono.wav", tuning());
    let tap = source.tap();

    let stop = Arc::new(AtomicBool::new(false));
    let (mut reader, mime) = tap.reader(stop.clone());
    assert_eq!(mime, "audio/wav");
    let mut head = [0; 100];
    reader.read_exact(&mut head).expect("what is there");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(reader.read(&mut head).is_err());

    let (mut reader, _) = tap.reader(Arc::new(AtomicBool::new(false)));
    drop(source);
    reader.read_exact(&mut head).expect("still on disk");
    assert!(reader.read(&mut head).is_err(), "nothing more will come");
}

#[test]
fn going_back_works_while_the_length_is_unknown() {
    // As served by a transcoding server: no length until the download ends.
    for name in ["mono.wav", "mono.flac", "tone.mp3"] {
        let server = Server::new();
        server.script(name, [Fault::NoLengthStall(fixture(name).len() * 9 / 10)]);
        // The client must not give up on the stall and ask again, which would
        // tell it the length halfway through the test.
        let tuning = Tuning {
            stall: Duration::from_secs(60),
            ..tuning()
        };
        let mut rig = Rig::with(8000, 1, tuning);
        rig.player.play(server.track(1, name));
        rig.until_heard(4000);
        // Seek with the decoder waiting for the network, not wherever it got to.
        rig.run_until("the download to run dry", |r| {
            r.player.status().state == PlayState::Loading
        });
        let first = rig.heard.clone();
        rig.seek_paused(Duration::from_millis(125));
        rig.heard.clear();
        rig.player.resume();
        // Served from what is here: the stall only ends at `release`.
        rig.until_heard(2000);
        let error = rms_error(&rig.heard[200..], &first[1200..3000]);
        assert!(error < 0.02, "{name}: rms error {error}");
        server.release();
        rig.until_event("Finished(1)");
        assert_eq!(rig.log(), ["Started(1)", "Finished(1)"], "{name}");
    }
}

#[test]
fn going_back_works_after_a_download_that_started_without_a_length() {
    let server = Server::new();
    server.script("mono.wav", [Fault::NoLength]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_heard(2000);
    // Paused, or the track could end, and take the waveform with it, before the
    // analysis catches up. A complete one means the whole file has arrived.
    rig.player.pause();
    rig.run_until("the download", |r| {
        r.player
            .waveform()
            .is_some_and(|w| w.known == w.peaks.len())
    });
    rig.seek_paused(Duration::from_millis(125));
    rig.heard.clear();
    rig.player.resume();
    rig.until_event("Finished(1)");
    assert_eq!(rig.heard, wav_samples("mono.wav")[1000..]);
    assert_eq!(server.requests("mono.wav").len(), 1);
}
