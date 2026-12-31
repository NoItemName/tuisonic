//! Losing and reopening the output.
use std::time::Duration;

use rusonic_cli_domain::{PlayState, Player};

use super::support::*;
use crate::Tuning;

/// Kills the device while paused and returns once a new one is filled.
fn lose_and_reopen(rig: &mut Rig, lose: impl FnOnce(&Device)) {
    let opens = rig.device.lock().opens;
    lose(&rig.device);
    wait_for("the new device", || rig.device.lock().opens > opens);
}

#[test]
fn a_broken_stream_is_reopened_at_the_same_position() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_heard(3000);
    rig.player.pause();
    // The status trails the callbacks; let it catch up with what was heard.
    wait_for("the position", || {
        rig.player.status().position == Duration::from_millis(375)
    });
    lose_and_reopen(&mut rig, Device::break_stream);
    rig.until_queued(100);
    assert_eq!(
        rig.device.streams.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(rig.player.status().position, Duration::from_millis(375));
    // A new stream starts with its gain at the current volume.
    rig.player.resume();
    rig.until_event("Finished(1)");
    assert_eq!(rig.log(), ["Started(1)", "Finished(1)"]);
    assert_eq!(rig.heard, wav_samples("mono.wav"));
}

#[test]
fn a_device_that_goes_silent_is_reopened() {
    let server = Server::new();
    let mut rig = Rig::with(
        8000,
        1,
        Tuning {
            silence: Duration::from_millis(300),
            ..tuning()
        },
    );
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_heard(3000);
    // Callbacks just stop; no error is raised.
    rig.player.pause();
    lose_and_reopen(&mut rig, |d| d.lock().stalled = true);
    rig.player.resume();
    rig.until_event("Finished(1)");
    assert_eq!(rig.heard, wav_samples("mono.wav"));
}

#[test]
fn losing_the_device_with_a_track_queued_keeps_the_order() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    rig.until_heard(6000);
    rig.until_queued(8000);
    lose_and_reopen(&mut rig, Device::break_stream);
    rig.until_event("Finished(2)");
    assert_eq!(rig.log(), ["Started(1)", "Started(2)", "Finished(2)"]);
    let both = [wav_samples("mono.wav"), wav_samples("second.wav")].concat();
    assert_eq!(rig.heard, both);
}

#[test]
fn losing_the_device_with_a_track_loading_keeps_it_prepared() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    rig.until_heard(1000);
    lose_and_reopen(&mut rig, Device::break_stream);
    rig.until_event("Finished(2)");
    assert_eq!(rig.heard.len(), 20000);
}

#[test]
fn an_idle_player_reopens_without_events() {
    let mut rig = Rig::new(8000, 1);
    lose_and_reopen(&mut rig, Device::break_stream);
    assert_eq!(rig.player.status().state, PlayState::Stopped);
    assert!(rig.log().is_empty());
}

#[test]
fn a_device_that_does_not_come_back_fails_the_track_but_not_the_player() {
    let server = Server::new();
    let mut rig = Rig::with(
        8000,
        1,
        Tuning {
            silence: Duration::from_millis(300),
            reopen_window: Duration::from_millis(10),
            ..tuning()
        },
    );
    rig.player.play(server.track(1, "mono.wav"));
    rig.player.prepare_next(Some(server.track(2, "second.wav")));
    rig.until_heard(1000);
    {
        let mut d = rig.device.lock();
        d.fail_opens = 1;
        d.stalled = true;
    }
    rig.device.break_stream();
    rig.wait_events(2);
    assert_eq!(rig.log(), ["Started(1)", "Failed(1)"]);
    assert_eq!(rig.failures(), ["audio output lost: no such device"]);
    wait_for("stopped", || {
        rig.player.status().state == PlayState::Stopped
    });

    // Plugged back in: the next request finds the dead stream and replaces it.
    rig.heard.clear();
    rig.player.play(server.track(3, "second.wav"));
    rig.until_event("Finished(3)");
    assert_eq!(rig.heard, wav_samples("second.wav"));
}

#[test]
fn a_device_lost_twice_in_a_row_is_given_up() {
    let server = Server::new();
    let mut rig = Rig::new(8000, 1);
    rig.player.play(server.track(1, "mono.wav"));
    rig.until_heard(1000);
    lose_and_reopen(&mut rig, Device::break_stream);
    rig.until_queued(100);
    rig.device.break_stream();
    rig.wait_events(2);
    assert_eq!(
        rig.failures(),
        ["audio output lost: the device keeps failing"]
    );
    assert_eq!(rig.device.lock().opens, 2);
}
