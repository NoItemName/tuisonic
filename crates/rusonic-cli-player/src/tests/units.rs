//! The callback body, channel mapping and container quirks.
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use cpal::ErrorKind;
use symphonia::core::formats::SeekMode;

use super::support::{fixture, frequency};
use crate::convert::Convert;
use crate::dec::Dec;
use crate::output::{Controls, TAP, is_fatal, wire};

#[test]
fn volume_is_cubic_and_takes_ten_milliseconds_to_swing() {
    let controls = Arc::new(Controls::new(0.0));
    // 1000 Hz: a full swing is 10 frames.
    let (mut ring, mut renderer) = wire(&controls, 1000, 1);
    for _ in 0..40 {
        ring.push(1.0).expect("room");
    }
    controls.volume.store(1.0f32.to_bits(), Ordering::Relaxed);
    let mut out = [0.0f32; 20];
    renderer.render(&mut out);
    for (i, v) in out.iter().enumerate() {
        let want = (0.1 * (i + 1) as f32).min(1.0);
        assert!((v - want).abs() < 1e-5, "frame {i}: {v}");
    }
    controls.volume.store(0.5f32.to_bits(), Ordering::Relaxed);
    renderer.render(&mut out);
    assert!((out[19] - 0.125).abs() < 1e-5, "{}", out[19]);
}

#[test]
fn integer_devices_get_scaled_samples_and_silence_on_underrun() {
    let controls = Arc::new(Controls::new(1.0));
    let (mut ring, mut renderer) = wire(&controls, 1000, 2);
    for v in [0.5, -0.5, 0.25] {
        ring.push(v).expect("room");
    }
    let mut out = [7i16; 6];
    renderer.render(&mut out);
    // The lone third sample is not a whole frame yet.
    assert_eq!(out, [16384, -16384, 0, 0, 0, 0]);
    assert_eq!(controls.consumed.load(Ordering::SeqCst), 1);
    assert_eq!(controls.beats.load(Ordering::SeqCst), 1);
}

#[test]
fn a_flush_drops_the_queue_and_counts_it_as_consumed() {
    let controls = Arc::new(Controls::new(1.0));
    let (mut ring, mut renderer) = wire(&controls, 1000, 2);
    for _ in 0..10 {
        ring.push(0.5).expect("room");
    }
    controls.flush.fetch_add(1, Ordering::SeqCst);
    let mut out = [1.0f32; 4];
    renderer.render(&mut out);
    assert_eq!(out, [0.0; 4]);
    assert_eq!(controls.consumed.load(Ordering::SeqCst), 5);
    assert_eq!(controls.flushed.load(Ordering::SeqCst), 1);
}

#[test]
fn the_tap_holds_the_latest_mono_mix_before_volume() {
    let controls = Arc::new(Controls::new(0.5));
    let (mut ring, mut renderer) = wire(&controls, 20_000, 2);
    for i in 0..TAP + 3 {
        ring.push(i as f32).expect("room");
        ring.push(i as f32 + 1.0).expect("room");
    }
    let mut out = vec![0.0f32; (TAP + 3) * 2];
    renderer.render(&mut out);
    let mut last = [0.0; 2];
    controls.read_tap(&mut last);
    assert_eq!(last, [(TAP + 1) as f32 + 0.5, (TAP + 2) as f32 + 0.5]);
    // Asking for more than is kept pads the front.
    let mut long = vec![9.0; TAP + 2];
    controls.read_tap(&mut long);
    assert_eq!(long[..2], [0.0, 0.0]);
    assert_eq!(long[2], 3.5);
}

#[test]
fn only_errors_that_end_the_stream_are_fatal() {
    for kind in [
        ErrorKind::Xrun,
        ErrorKind::DeviceChanged,
        ErrorKind::RealtimeDenied,
    ] {
        assert!(!is_fatal(kind));
    }
    assert!(is_fatal(ErrorKind::DeviceNotAvailable));
}

fn converted(source: usize, device: usize, input: &[f32]) -> Vec<f32> {
    let mut convert = Convert::new((8000, source), 8000, device).expect("convert");
    let mut out = Vec::new();
    convert.push(input, &mut out).expect("push");
    convert.finish(&mut out).expect("finish");
    out
}

#[test]
fn channels_are_mapped() {
    assert_eq!(converted(2, 1, &[0.2, 0.4, -1.0, 0.0]), [0.3, -0.5]);
    assert_eq!(converted(1, 2, &[0.2]), [0.2, 0.2]);
    assert_eq!(converted(1, 4, &[0.2]), [0.2, 0.2, 0.0, 0.0]);
    assert_eq!(converted(4, 2, &[1.0, 2.0, 3.0, 4.0]), [1.0, 2.0]);
    assert_eq!(converted(2, 3, &[1.0, 2.0]), [1.0, 2.0, 0.0]);
}

#[test]
fn resampling_keeps_the_length_in_uneven_pieces() {
    let tone: Vec<f32> = (0..3000)
        .map(|i| (std::f32::consts::TAU * 500.0 * i as f32 / 44100.0).sin())
        .collect();
    let mut convert = Convert::new((44100, 1), 48000, 1).expect("convert");
    let mut out = Vec::new();
    for piece in tone.chunks(700) {
        convert.push(piece, &mut out).expect("push");
    }
    convert.finish(&mut out).expect("finish");
    assert_eq!(out.len(), (3000.0f64 * 48000.0 / 44100.0).ceil() as usize);
    let f = frequency(&out[200..3000], 48000);
    assert!((f - 500.0).abs() < 2.0, "{f}");
}

#[test]
fn an_impossible_rate_is_an_error() {
    assert!(Convert::new((0, 1), 48000, 2).is_err());
}

fn decoded(bytes: Vec<u8>, mime: &str, ext: Option<&str>) -> usize {
    let mut dec = Dec::open(Box::new(Cursor::new(bytes)), mime, ext).expect("open");
    let (mut pcm, mut tmp, mut frames) = (Vec::new(), Vec::new(), 0);
    while dec.next(&mut pcm, &mut tmp).expect("decode") {
        frames += pcm.len() / dec.channels;
    }
    frames
}

/// Byte offset just after the first `tag`.
fn after(bytes: &[u8], tag: &[u8]) -> usize {
    bytes.windows(4).position(|w| w == tag).expect("box") + 4
}

#[test]
fn an_mp4_edit_of_unspecified_length_keeps_the_audio() {
    let mut bytes = fixture("tone.m4a");
    // elst: version and flags, entry count, then the segment duration.
    let at = after(&bytes, b"elst") + 8;
    bytes[at..at + 4].fill(0);
    // As written by fragmented muxers: only the start is trimmed.
    let frames = decoded(bytes, "audio/mp4", None);
    assert!((66150..66150 + 2048).contains(&frames), "{frames}");
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Rewrites the version 0 `mvhd` or `elst` box as version 1, with 64 bit times,
/// growing every box around it. These boxes follow the audio, so no offset moves.
fn widen(bytes: &mut Vec<u8>, tag: &[u8], parents: &[&[u8]], times: &[usize]) {
    let body = after(bytes, tag);
    bytes[body] = 1;
    for &at in times.iter().rev() {
        bytes.splice(body + at..body + at, [0; 4]);
    }
    for name in parents.iter().copied().chain([tag]) {
        let start = after(bytes, name) - 8;
        let size = be32(bytes, start) + 4 * times.len() as u32;
        bytes[start..start + 4].copy_from_slice(&size.to_be_bytes());
    }
}

#[test]
fn mp4_files_with_64_bit_boxes_are_trimmed_too() {
    let mut bytes = fixture("tone.m4a");
    // Creation, modification and duration.
    widen(&mut bytes, b"mvhd", &[b"moov"], &[4, 8, 16]);
    // Segment duration and media time of the only entry.
    widen(&mut bytes, b"elst", &[b"moov", b"trak", b"edts"], &[8, 12]);
    // The muxer leaves a `free` box before `mdat` so its size can become 64 bit.
    let free = after(&bytes, b"free") - 8;
    assert_eq!(be32(&bytes, free), 8);
    let size = u64::from(be32(&bytes, free + 8)) + 8;
    bytes[free..free + 4].copy_from_slice(&1u32.to_be_bytes());
    bytes[free + 4..free + 8].copy_from_slice(b"mdat");
    bytes[free + 8..free + 16].copy_from_slice(&size.to_be_bytes());
    assert_eq!(decoded(bytes, "audio/mp4", None), 66150);
}

#[test]
fn a_broken_box_size_is_not_a_crash() {
    // A first box claiming the largest possible 64 bit size.
    let mut bytes = vec![0, 0, 0, 1, b'f', b'r', b'e', b'e'];
    bytes.extend([0xff; 8]);
    bytes.extend([0; 32]);
    assert!(Dec::open(Box::new(Cursor::new(bytes)), "audio/mp4", None).is_err());
    // And one smaller than its own header.
    let bytes = vec![0, 0, 0, 2, b'f', b'r', b'e', b'e', 0, 0];
    assert!(Dec::open(Box::new(Cursor::new(bytes)), "audio/mp4", None).is_err());
}

#[test]
fn formats_are_recognised_without_hints() {
    assert_eq!(decoded(fixture("mono.flac"), "", None), 12000);
    assert_eq!(decoded(fixture("tone.m4a"), "", Some("m4a")), 66150);
}

#[test]
fn an_impossible_seek_time_is_an_error() {
    let cursor = Cursor::new(fixture("mono.wav"));
    let mut dec = Dec::open(Box::new(cursor), "audio/wav", None).expect("open");
    assert!(dec.seek(f64::INFINITY, SeekMode::Accurate).is_err());
    assert_eq!(dec.duration_secs(), Some(1.5));
}

#[test]
fn player_errors_are_told_in_the_chosen_language() {
    use rusonic_cli_domain::Lang;
    let error = crate::PlayerError::Output("busy".into());
    assert_eq!(error.message(Lang::Es), "salida de audio: busy");
    assert_eq!(error.message(Lang::En), "audio output: busy");
}
