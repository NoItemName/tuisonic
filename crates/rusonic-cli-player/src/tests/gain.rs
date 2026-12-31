//! ReplayGain: where it changes, where it comes from and what it leaves alone.
use rusonic_cli_domain::{GainMode, Player, ReplayGain, Track};

use super::support::*;

const HALF_DB: f32 = -6.0206;

fn scaled(name: &str, by: f32) -> Vec<f32> {
    wav_samples(name).into_iter().map(|v| v * by).collect()
}

fn close(heard: &[f32], want: &[f32]) {
    assert_eq!(heard.len(), want.len());
    let worst = heard
        .iter()
        .zip(want)
        .fold(0.0f32, |a, (h, w)| a.max((h - w).abs()));
    assert!(worst < 1e-4, "off by {worst}");
}

fn with_gain(track: Track, gain: f32, peak: Option<f32>) -> Track {
    Track {
        replay_gain: ReplayGain {
            track_gain: Some(gain),
            track_peak: peak,
            ..ReplayGain::default()
        },
        ..track
    }
}

#[test]
fn the_gain_changes_on_the_sample_where_the_track_does() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.set_replaygain(GainMode::Track);
    let first = with_gain(server.track(1, "mono.wav"), HALF_DB, None);
    let second = with_gain(server.track(2, "second.wav"), 2.0 * HALF_DB, None);
    rig.player.play(first);
    rig.player.prepare_next(Some(second));
    rig.until_event("Finished(2)");
    let mut want = scaled("mono.wav", 0.5);
    want.extend(scaled("second.wav", 0.25));
    close(&rig.heard, &want);
    assert_eq!(rig.player.status().volume, 1.0, "the volume is the user's");
}

#[test]
fn a_boost_stops_at_the_peak_and_off_changes_nothing() {
    let server = Server::new();
    for (mode, peak, factor) in [
        (GainMode::Track, Some(0.8), 1.25),
        (GainMode::Track, None, 1.0),
        (GainMode::Off, Some(0.5), 1.0),
    ] {
        let mut rig = Rig::new(8000, 1);
        rig.player.set_replaygain(mode);
        rig.player
            .play(with_gain(server.track(1, "second.wav"), 12.0, peak));
        rig.until_event("Finished(1)");
        close(&rig.heard, &scaled("second.wav", factor));
    }
}

#[test]
fn the_tags_of_the_file_serve_when_the_server_says_nothing() {
    let server = Server::with_files(
        ["tagged.flac", "tagged.mp3", "tagged.opus"]
            .map(|n| (n, fixture(n)))
            .to_vec(),
    );
    let level = |name: &str, mode: GainMode, rate: u32| {
        let mut rig = Rig::new(rate, 1);
        rig.player.set_replaygain(mode);
        rig.player.play(server.track(1, name));
        rig.until_event("Finished(1)");
        let heard = &rig.heard[rig.heard.len() / 4..rig.heard.len() * 3 / 4];
        heard.iter().fold(0.0f32, |a, v| a.max(v.abs()))
    };
    for (name, rate) in [
        ("tagged.flac", 8000),
        ("tagged.mp3", 8000),
        ("tagged.opus", 48000),
    ] {
        let off = level(name, GainMode::Off, rate);
        let track = level(name, GainMode::Track, rate);
        assert!(
            (track / off - 0.25).abs() < 0.01,
            "{name}: {track} of {off}"
        );
    }
    let off = level("tagged.flac", GainMode::Off, 8000);
    let album = level("tagged.flac", GainMode::Album, 8000);
    assert!((album / off - 0.5).abs() < 0.01, "{album} of {off}");
}
