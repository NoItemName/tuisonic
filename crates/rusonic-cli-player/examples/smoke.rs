//! Plays two streams silently and checks pause, seek, gapless advance and finish.
//! Reads `SMOKE_URL1`, `SMOKE_URL2` and optionally `SMOKE_EXT1`, `SMOKE_EXT2`.
use std::process::ExitCode;
use std::sync::mpsc::Receiver;
use std::thread::sleep;
use std::time::{Duration, Instant};

use rusonic_cli_domain::{Player, PlayerEvent, SecretUrl, Track};
use rusonic_cli_player::NativePlayer;

fn track(n: u64) -> Result<Track, String> {
    let url =
        std::env::var(format!("SMOKE_URL{n}")).map_err(|_| format!("SMOKE_URL{n} is not set"))?;
    Ok(Track {
        token: n,
        url: SecretUrl::new(url),
        suffix: std::env::var(format!("SMOKE_EXT{n}")).ok(),
        transcode: None,
        duration: None,
        replay_gain: Default::default(),
    })
}

fn report(p: &NativePlayer, label: &str) {
    let s = p.status();
    let mut buf = [0f32; 4096];
    p.samples(&mut buf);
    let rms = (buf.iter().map(|v| v * v).sum::<f32>() / buf.len() as f32).sqrt();
    println!(
        "{label}: {:?} token={:?} pos={:.2} dur={:?} rms={rms:.3} rate={}",
        s.state,
        s.token,
        s.position.as_secs_f64(),
        s.duration
            .map(|d| (d.as_secs_f64() * 100.0).round() / 100.0),
        s.sample_rate
    );
}

fn expect_event(rx: &Receiver<PlayerEvent>, want: &str, secs: u64) -> Result<(), String> {
    let begin = Instant::now();
    let event = rx
        .recv_timeout(Duration::from_secs(secs))
        .map_err(|_| format!("no event, wanted {want}"))?;
    println!(
        "event {event:?} after {:.2}s",
        begin.elapsed().as_secs_f64()
    );
    if format!("{event:?}") == want {
        Ok(())
    } else {
        Err(format!("wanted {want}"))
    }
}

fn run() -> Result<(), String> {
    let (p, rx) = NativePlayer::new().map_err(|e| e.to_string())?;
    // Silent: volume 0 before anything is queued.
    p.set_volume(0.0);
    let (first, second) = (track(1)?, track(2)?);
    p.play(first);
    p.prepare_next(Some(second));
    expect_event(&rx, "Started(1)", 15)?;
    for _ in 0..2 {
        sleep(Duration::from_secs(1));
        report(&p, "playing");
    }
    p.pause();
    sleep(Duration::from_millis(200));
    let held = p.status().position;
    sleep(Duration::from_millis(500));
    report(&p, "paused");
    if p.status().position != held {
        return Err("position moved while paused".into());
    }
    p.resume();
    sleep(Duration::from_millis(500));
    report(&p, "resumed");
    let duration = p.status().duration.ok_or("no duration")?;
    p.seek(duration.saturating_sub(Duration::from_secs(3)));
    sleep(Duration::from_millis(700));
    report(&p, "sought");
    expect_event(&rx, "Started(2)", 10)?;
    sleep(Duration::from_millis(500));
    report(&p, "second");
    p.seek(Duration::from_secs(5));
    sleep(Duration::from_millis(700));
    report(&p, "sought back");
    let duration = p.status().duration.ok_or("no duration")?;
    p.seek(duration.saturating_sub(Duration::from_secs(2)));
    expect_event(&rx, "Finished(2)", 10)?;
    report(&p, "end");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("OK");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("FAIL: {e}");
            ExitCode::FAILURE
        }
    }
}
