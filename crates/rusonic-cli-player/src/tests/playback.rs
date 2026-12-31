//! Formats, seek, gapless, transport and events.
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use rusonic_cli_domain::{PlayState, Player};

use super::support::*;
use crate::{PlayerError, Tuning};

/// Plays a single track to its end and returns what came out.
fn played(name: &str, rate: u32, channels: usize) -> Vec<f32> {
    let server = Server::new();
    let mut rig = Rig::new(rate, channels);
    rig.player.play(server.track(1, name));
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Started(1)", "Finished(1)"]);
    // The status is published just after the event.
    rig.until_state(PlayState::Stopped);
    rig.heard
}

#[test]
fn lossless_formats_come_out_sample_for_sample() {
    for (name, reference) in [
        ("mono.wav", "mono.wav"),
        ("mono.flac", "mono.wav"),
        ("second.flac", "second.wav"),
    ] {
        assert_eq!(played(name, 8000, 1), wav_samples(reference), "{name}");
    }
    for name in ["stereo.wav", "stereo.flac"] {
        assert_eq!(played(name, 8000, 2), wav_samples("stereo.wav"), "{name}");
    }
    assert_eq!(played("rate11k.flac", 11025, 1), wav_samples("rate11k.wav"));
}

#[test]
fn lossy_formats_keep_length_alignment_and_pitch() {
    for (name, rate) in [
        ("tone.mp3", 44100),
        ("tone.ogg", 44100),
        ("tone.opus", 48000),
        ("tone.m4a", 44100),
    ] {
        let heard = played(name, rate, 1);
        let frames = rate as usize * 3 / 2;
        assert_eq!(heard.len(), frames, "{name} length");
        let f = frequency(&heard[1000..frames - 1000], rate);
        assert!((f - 440.0).abs() < 1.0, "{name}: {f} Hz");
        // Encoder delay left in would shift the phase.
        let error = rms_error(
            &heard[2000..frames - 2000],
            &sine(440.0, rate, 2000, frames - 4000),
        );
        // One sample off gives at least 0.027.
        assert!(error < 0.022, "{name}: rms error {error}");
    }
}

#[test]
fn a_mono_file_fills_both_speakers_and_stereo_stays_apart() {
    let mono = wav_samples("mono.wav");
    let both: Vec<f32> = mono.iter().flat_map(|&v| [v, v]).collect();
    assert_eq!(played("mono.wav", 8000, 2), both);
    let heard = played("stereo.flac", 8000, 2);
    for (side, want) in [(0, 500.0), (1, 1200.0)] {
        let f = frequency(&channel(&heard, 2, side), 8000);
        assert!((f - want).abs() < 2.0, "channel {side}: {f} Hz");
    }
}

#[test]
fn another_device_rate_keeps_length_and_pitch() {
    let heard = played("rate11k.wav", 48000, 2);
    assert_eq!(heard.len(), 48000 * 2);
    let f = frequency(&channel(&heard, 2, 0)[500..47500], 48000);
    assert!((f - 600.0).abs() < 1.0, "{f} Hz");
}

#[test]
fn seek_lands_on_the_exact_sample() {
    for name in ["mono.wav", "mono.flac"] {
        let server = Server::new();
        let mut rig = Rig::new(8000, 1);
        rig.player.play(server.track(1, name));
        rig.until_heard(3000);
        // Forwards, then backwards.
        for millis in [1100u64, 250] {
            rig.seek_paused(Duration::from_millis(millis));
            rig.heard.clear();
            rig.player.resume();
            rig.until_heard(800);
            let at = millis as usize * 8;
            assert_eq!(
                rig.heard,
                wav_samples("mono.wav")[at..at + 800],
                "{name} at {millis} ms"
            );
        }
    }
}

#[test]
fn a_seek_asked_right_after_play_starts_there() {
    // How a restored queue goes on from where it was.
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.seek(Duration::from_millis(500));
    rig.until_event("Finished(1)");
    assert_eq!(rig.heard, wav_samples("mono.wav")[4000..]);
}

#[test]
fn seek_in_lossy_formats_lands_on_the_target() {
    for (name, rate) in [
        ("tone.mp3", 44100),
        ("tone.ogg", 44100),
        ("tone.opus", 48000),
        ("tone.m4a", 44100),
    ] {
        let server = Server::new();
        let mut rig = Rig::new(rate, 1);
        rig.player.play(server.track(1, name));
        rig.until_heard(1000);
        let at = rate as usize * 7 / 10;
        rig.seek_paused(Duration::from_millis(700));
        rig.heard.clear();
        rig.player.resume();
        rig.until_event("Finished(1)");
        assert_eq!(rig.heard.len(), rate as usize * 3 / 2 - at, "{name}");
        let n = rig.heard.len() - 2000;
        let error = rms_error(&rig.heard[..n], &sine(440.0, rate, at, n));
        assert!(error < 0.02, "{name}: rms error {error}");
    }
}

#[test]
fn seek_past_the_end_finishes_the_track() {
    for name in ["mono.wav", "tone.ogg"] {
        let server = Server::new();
        let mut rig = Rig::new(8000, 1);
        rig.player.play(server.track(1, name));
        rig.until_heard(1000);
        rig.player.seek(Duration::from_secs(600));
        rig.until_event("Finished(1)");
        assert_eq!(rig.log(), ["Started(1)", "Finished(1)"], "{name}");
    }
}

#[test]
fn seek_without_a_track_does_nothing() {
    let mut rig = Rig::new(8000, 1);
    rig.player.seek(Duration::from_secs(1));
    rig.player.prepare_next(None);
    assert_eq!(rig.player.status().state, PlayState::Stopped);
    assert_eq!(rig.player.status().position, Duration::ZERO);
    assert!(rig.log().is_empty());
}

#[test]
fn prepared_tracks_join_without_a_gap() {
    for ext in ["wav", "flac"] {
        let server = Server::new();
        let mut rig = Rig::new(8000, 1);
        rig.player.play(server.track(1, &format!("mono.{ext}")));
        rig.player
            .prepare_next(Some(server.track(2, &format!("second.{ext}"))));
        rig.until_event("Finished(2)");
        assert_eq!(rig.log(), ["Started(1)", "Started(2)", "Finished(2)"]);
        let both = [wav_samples("mono.wav"), wav_samples("second.wav")].concat();
        assert_eq!(rig.heard, both, "{ext}");
    }
}

#[test]
fn the_join_holds_between_different_rates() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player
        .prepare_next(Some(server.track(2, "rate11k.wav")));
    rig.until_event("Finished(2)");
    assert_eq!(rig.heard.len(), 12000 + 8000);
    assert_eq!(rig.heard[..12000], wav_samples("mono.wav"));
    let f = frequency(&rig.heard[12200..19800], 8000);
    assert!((f - 600.0).abs() < 1.0, "{f} Hz");
}

#[test]
fn a_late_preload_still_joins_and_duration_follows_the_audible_track() {
    let server = Server::new();
    let mut rig = Rig::with(
        8000,
        1,
        Tuning {
            preload: Duration::from_millis(100),
            ..tuning()
        },
    );
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    rig.until_heard(1000);
    rig.run_until("duration of the first", |r| {
        r.player.status().duration == Some(Duration::from_millis(1500))
    });
    assert!(server.requests("second.wav").is_empty(), "loaded too early");
    rig.until_event("Started(2)");
    rig.run_until("duration of the second", |r| {
        r.player.status().duration == Some(Duration::from_secs(1))
    });
    assert_eq!(rig.player.status().token, Some(2));
    rig.until_event("Finished(2)");
    assert_eq!(rig.heard.len(), 20000);
}

/// Plays `mono.wav` up to the point where the audio of the prepared
/// `second.wav` is already queued behind it, then stops pulling.
fn with_next_queued(server: &Server) -> Rig {
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    rig.until_heard(6000);
    // 6000 frames of the first track are left, so the ring also holds the second.
    rig.until_queued(8000);
    rig
}

#[test]
fn replacing_a_queued_track_rewinds_and_joins_the_new_one() {
    let server = Server::new();
    let mut rig = with_next_queued(&server);
    rig.player.pause();
    let before = rig.flushes();
    rig.player
        .prepare_next(Some(server.track(3, "rate11k.wav")));
    wait_for("rewind", || {
        rig.device.pull(0);
        rig.flushes() > before
    });
    rig.player.resume();
    rig.until_event("Finished(3)");
    assert_eq!(rig.log(), ["Started(1)", "Started(3)", "Finished(3)"]);
    assert_eq!(rig.heard[..12000], wav_samples("mono.wav"));
    assert_eq!(rig.heard.len(), 20000);
}

#[test]
fn cancelling_a_queued_track_ends_after_the_current_one() {
    let server = Server::new();
    let mut rig = with_next_queued(&server);
    rig.player.pause();
    let before = rig.flushes();
    rig.player.prepare_next(None);
    wait_for("rewind", || {
        rig.device.pull(0);
        rig.flushes() > before
    });
    rig.player.resume();
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Started(1)", "Finished(1)"]);
    assert_eq!(rig.heard, wav_samples("mono.wav"));
}

#[test]
fn preparing_the_same_track_again_changes_nothing() {
    let server = Server::new();
    let mut rig = with_next_queued(&server);
    let before = rig.flushes();
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    rig.until_event("Finished(2)");
    assert_eq!(rig.flushes(), before);
    assert_eq!(rig.heard.len(), 20000);
    assert_eq!(server.requests("second.wav").len(), 1);
}

#[test]
fn replacing_a_track_that_queued_nothing_leaves_the_audio_alone() {
    let server = Server::new();
    server.script("second.wav", [Fault::Stall(0)]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    // The first track is fully queued and the second is being waited for.
    rig.until_heard(8000);
    rig.until_queued(4000);
    let before = rig.flushes();
    rig.player
        .prepare_next(Some(server.track(3, "rate11k.wav")));
    rig.until_event("Finished(3)");
    assert_eq!(rig.flushes(), before, "queued audio was thrown away");
    assert_eq!(rig.log(), ["Started(1)", "Started(3)", "Finished(3)"]);
    assert_eq!(rig.heard[..12000], wav_samples("mono.wav"));
    assert_eq!(rig.heard.len(), 20000);
}

#[test]
fn replacing_before_it_is_queued_plays_only_the_new_one() {
    for preload in [Duration::ZERO, Duration::from_secs(8)] {
        let server = Server::new();
        let mut rig = Rig::with(
            8000,
            1,
            Tuning {
                preload,
                ..tuning()
            },
        );
        rig.player.play(server.track(1, "mono.wav"));
        rig.player.prepare_next(Some(server.track(2, "second.wav")));
        rig.until_heard(100);
        rig.player
            .prepare_next(Some(server.track(3, "rate11k.wav")));
        rig.until_event("Finished(3)");
        assert_eq!(rig.log(), ["Started(1)", "Started(3)", "Finished(3)"]);
        assert_eq!(rig.heard.len(), 20000);
    }
}

#[test]
fn seeking_back_from_a_queued_join_keeps_the_prepared_track() {
    let server = Server::new();
    let mut rig = with_next_queued(&server);
    rig.seek_paused(Duration::from_secs(1));
    rig.heard.clear();
    rig.player.resume();
    rig.until_event("Finished(2)");
    let want = [&wav_samples("mono.wav")[8000..], &wav_samples("second.wav")].concat();
    assert_eq!(rig.heard, want);
}

#[test]
fn a_failed_prepared_track_is_reported_before_the_current_one_finishes() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player
        .prepare_next(Some(server.track(2, "missing.wav")));
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Started(1)", "Failed(2)", "Finished(1)"]);
    assert!(rig.failures()[0].contains("404"));
    assert_eq!(rig.heard, wav_samples("mono.wav"));
}

#[test]
fn a_failed_track_gives_way_to_the_prepared_one() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    server.script("mono.wav", [Fault::LateStatus(404)]);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    // Commands run in order: once the seek is done the next track is known.
    // Only then fail the first, or there might be nothing left to follow.
    rig.seek_paused(Duration::ZERO);
    server.release();
    rig.player.resume();
    rig.until_event("Finished(2)");
    assert_eq!(rig.log(), ["Failed(1)", "Started(2)", "Finished(2)"]);
    assert_eq!(rig.heard, wav_samples("second.wav"));
}

/// A WAV header with no audio at all.
fn empty_wav() -> Vec<u8> {
    let mut bytes = fixture("mono.wav");
    let at = bytes
        .windows(4)
        .position(|w| w == b"data")
        .expect("data chunk");
    bytes.truncate(at + 8);
    bytes[at + 4..at + 8].fill(0);
    let riff = (bytes.len() - 8) as u32;
    bytes[4..8].copy_from_slice(&riff.to_le_bytes());
    bytes
}

#[test]
fn an_empty_prepared_track_does_not_hang_the_player() {
    let server = Server::with_files(vec![("empty.wav", empty_wav())]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "empty.wav")));
    rig.until_event("Finished(1)");
    assert_eq!(rig.heard, wav_samples("mono.wav"));
    rig.until_state(PlayState::Stopped);
}

#[test]
fn an_empty_track_finishes_at_once() {
    let server = Server::with_files(vec![("empty.wav", empty_wav())]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "empty.wav"));
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Finished(1)"]);
}

#[test]
fn pause_freezes_the_position_and_silences_the_tap() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_heard(2000);
    let mut tap = [0.0; 512];
    rig.player.samples(&mut tap);
    assert_eq!(tap[..], wav_samples("mono.wav")[2000 - 512..2000]);

    rig.player.pause();
    rig.until_state(PlayState::Paused);
    let held = rig.player.status().position;
    assert_eq!(held, Duration::from_millis(250));
    for _ in 0..20 {
        rig.device.pull(256);
    }
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(rig.player.status().position, held);
    tap.fill(1.0);
    rig.player.samples(&mut tap);
    assert!(tap.iter().all(|&v| v == 0.0));

    rig.player.resume();
    rig.until_event("Finished(1)");
    assert_eq!(
        rig.heard,
        wav_samples("mono.wav"),
        "nothing lost or repeated"
    );
    // The event goes out just before the status that goes with it.
    rig.until_state(PlayState::Stopped);
    tap.fill(1.0);
    rig.player.samples(&mut tap);
    assert!(tap.iter().all(|&v| v == 0.0), "stopped");
}

#[test]
fn stop_discards_queued_audio_and_forgets_the_prepared_track() {
    let server = Server::new();
    let mut rig = with_next_queued(&server);
    let before = rig.flushes();
    rig.player.stop();
    wait_for("stop", || {
        rig.flushes() > before && rig.player.status().state == PlayState::Stopped
    });
    assert!(rig.device.pull(8000).is_empty(), "stale audio after stop");
    let status = rig.player.status();
    assert_eq!((status.token, status.duration), (None, None));
    assert_eq!(status.position, Duration::ZERO);
    assert_eq!(rig.log(), ["Started(1)"]);
}

#[test]
fn a_new_track_never_lets_the_old_audio_through() {
    let server = Server::new();
    for pause in [false, true] {
        let mut rig = Rig::new(8000, 1);
        rig.player.play(server.track(1, "mono.wav"));
        rig.until_heard(100);
        rig.until_queued(8000);
        if pause {
            rig.player.pause();
        }
        rig.player.play(server.track(2, "second.wav"));
        if pause {
            // Unpaused by `play` before the engine has even seen the command.
            assert_eq!(rig.device.pull(64), [], "old audio after play");
        }
        rig.heard.clear();
        rig.until_event("Started(2)");
        rig.until_event("Finished(2)");
        let second = wav_samples("second.wav");
        assert!(rig.heard.ends_with(&second), "pause: {pause}");
        if pause {
            assert_eq!(rig.heard, second);
        }
    }
}

#[test]
fn status_reports_loading_until_audio_arrives() {
    let server = Server::new();
    server.script("mono.wav", [Fault::Stall(0)]);
    let mut rig = Rig::new(8000, 1);
    assert_eq!(rig.player.status().sample_rate, 8000);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_state(PlayState::Loading);
    let mut tap = [1.0; 16];
    rig.player.samples(&mut tap);
    assert_eq!(tap, [0.0; 16]);
    server.release();
    rig.until_state(PlayState::Playing);
}

#[test]
fn volume_is_clamped_and_applied() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    for (set, kept) in [(2.0, 1.0), (-1.0, 0.0), (f32::NAN, 0.0), (0.5, 0.5)] {
        rig.player.set_volume(set);
        assert_eq!(rig.player.status().volume, kept, "{set}");
    }
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_event("Finished(1)");
    // The control is cubic.
    let want: Vec<f32> = wav_samples("mono.wav").iter().map(|v| v * 0.125).collect();
    assert_eq!(rig.heard[1000..], want[1000..]);
}

#[test]
fn dropping_the_player_ends_it_at_once_even_mid_download() {
    let server = Server::new();
    server.wall("mono.wav", 4000);
    let mut rig = Rig::with(8000, 1, ranged());
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_heard(100);
    let Rig {
        player,
        events,
        device,
        ..
    } = rig;
    let begin = Instant::now();
    drop(player);
    assert!(begin.elapsed() < Duration::from_secs(1));
    assert_eq!(device.streams.load(std::sync::atomic::Ordering::SeqCst), 0);
    wait_for("the engine to go", || {
        events.try_iter().count();
        events.try_recv().err() == Some(TryRecvError::Disconnected)
    });
}

#[test]
fn a_missing_device_is_reported_at_start() {
    let device = Device::new(8000, 1);
    device.lock().fail_opens = 1;
    let result = crate::NativePlayer::start(Box::new(device), tuning());
    let Err(e @ PlayerError::Output(_)) = result else {
        panic!("expected an output error");
    };
    assert_eq!(e.to_string(), "audio output: no such device");
}

#[test]
fn a_file_shorter_than_its_header_ends_early() {
    let mut half = fixture("mono.wav");
    half.truncate(12044);
    let server = Server::with_files(vec![("half.wav", half)]);
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "half.wav"));
    rig.until_event("Finished(1)");
    assert_eq!(rig.heard, wav_samples("mono.wav")[..6000]);

    rig.player.play(server.track(2, "half.wav"));
    rig.until_heard(7000);
    rig.player.seek(Duration::from_millis(900));
    // The header promises 1.5 s, so this is accepted and simply ends.
    rig.until_event("Finished(2)");
    assert!(rig.failures().is_empty());
}

#[test]
fn damaged_frames_are_skipped_rather_than_failing_the_track() {
    let mut bytes = fixture("tone.mp3");
    let middle = bytes.len() / 2;
    bytes[middle..middle + 100].fill(0x55);
    let server = Server::with_files(vec![("scratched.mp3", bytes)]);
    let mut rig = Rig::new(44100, 1);
    rig.player.play(server.track(1, "scratched.mp3"));
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Started(1)", "Finished(1)"]);
    // What the demuxer loses while it resynchronises is not ours to decide.
    assert!(
        (33000..=66150).contains(&rig.heard.len()),
        "{}",
        rig.heard.len()
    );
}

#[test]
fn seeks_worked_out_from_the_status_add_up() {
    let server = Server::new();
    let mut rig = Rig::new(48000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_event("Started(1)");
    rig.player.pause();
    rig.player.seek(Duration::ZERO);
    let step = Duration::from_millis(10);
    // As fast as a key repeats, and faster than the engine takes them.
    for n in 1..=20 {
        rig.player.seek(rig.player.status().position + step);
        assert_eq!(rig.player.status().position, step * n);
    }
    let last = rig.player.status().position;
    wait_for("the engine", || {
        rig.device.pull(0);
        rig.player.ahead().is_none()
    });
    assert_eq!(rig.player.status().position, last);
    // A new track starts from its own beginning.
    rig.player.seek(Duration::from_millis(500));
    rig.player.play(server.track(2, "mono.wav"));
    assert!(rig.player.ahead().is_none());
}
