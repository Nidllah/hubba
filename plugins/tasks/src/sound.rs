//! The soft click when the person drops a card in Done (T-256). Off until it is turned on
//! in Settings → Tasks; nothing here runs, and no sound is opened, before that.
//!
//! The sound is worked out when it is played, like a tap on a small wooden bar, so there is
//! no sound file in hubba. The system's own player plays it, so there is no sound library.

/// Samples per second.
const RATE: u32 = 44_100;
/// The tones in it: how high (Hz), how loud, and how fast each fades (seconds).
const TONES: [(f32, f32, f32); 3] = [
    (420.0, 0.30, 0.023),
    (1140.0, 0.10, 0.0125),
    (1900.0, 0.037, 0.009),
];
/// How long it takes to get loud, and the whole sound.
const ATTACK: f32 = 0.002;
const LENGTH: f32 = 0.15;
/// The part of a WAV file before its samples.
const HEADER: usize = 44;

/// Play it, without waiting for it. A computer that can't play sounds stays silent.
pub fn click() {
    let _ = std::thread::Builder::new()
        .name("hubba-click".into())
        .spawn(|| play(&wav()));
}

/// The click as a WAV file: one channel, 16 bits.
fn wav() -> Vec<u8> {
    let samples = (RATE as f32 * LENGTH) as u32;
    let bytes = samples * 2;
    let mut out = Vec::with_capacity(HEADER + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend([1, 0, 1, 0]); // plain samples, one channel
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]); // bytes and bits per sample
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    for i in 0..samples {
        let t = i as f32 / RATE as f32;
        let tone = |(hz, loud, fades): (f32, f32, f32)| {
            loud * (-t / fades).exp() * (std::f32::consts::TAU * hz * t).sin()
        };
        let all: f32 = TONES.into_iter().map(tone).sum();
        // In and out from silence, or it would crackle.
        let edge = (t / ATTACK).min((LENGTH - t) / ATTACK).clamp(0.0, 1.0);
        out.extend(((all * edge * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    out
}

#[cfg(windows)]
fn play(wav: &[u8]) {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
    // SAFETY: with SND_MEMORY the address is that of a whole WAV file. With SND_SYNC it is
    // only read until the call returns, and `wav` lives longer than that.
    unsafe {
        PlaySoundW(
            wav.as_ptr().cast(),
            std::ptr::null_mut(),
            SND_MEMORY | SND_SYNC | SND_NODEFAULT,
        );
    }
}

/// PulseAudio's player (also there with PipeWire), or else ALSA's.
#[cfg(target_os = "linux")]
fn play(wav: &[u8]) {
    let rate = format!("--rate={RATE}");
    let pulse = [
        "--playback",
        "--raw",
        "--format=s16le",
        "--channels=1",
        &rate,
        "--latency-msec=30",
        "--client-name=hubba",
    ];
    let _ = feed("pacat", &pulse, &wav[HEADER..]) || feed("aplay", &["-q", "-"], wav);
}

/// Run a player that takes the sound on its standard input. Did it play?
#[cfg(target_os = "linux")]
fn feed(player: &str, args: &[&str], sound: &[u8]) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let started = Command::new(player)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = started else { return false };
    // Closed right after, which is how it knows that this was all.
    let fed = child
        .stdin
        .take()
        .is_some_and(|mut to| to.write_all(sound).is_ok());
    child.wait().is_ok_and(|end| end.success()) && fed
}

/// `afplay` only plays files.
#[cfg(target_os = "macos")]
fn play(wav: &[u8]) {
    let file = std::env::temp_dir().join(format!("hubba-click-{}.wav", std::process::id()));
    if std::fs::write(&file, wav).is_ok() {
        let _ = std::process::Command::new("/usr/bin/afplay")
            .arg(&file)
            .status();
    }
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn play(_: &[u8]) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_click_is_short_soft_and_starts_and_ends_silent() {
        let wav = wav();
        let said = |at: usize| u32::from_le_bytes(wav[at..at + 4].try_into().unwrap()) as usize;
        assert_eq!((said(4), said(40)), (wav.len() - 8, wav.len() - HEADER));
        let samples: Vec<i16> = wav[HEADER..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b))
            .collect();
        let loudest = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((8_000..16_000).contains(&loudest), "{loudest}");
        assert_eq!(samples[0], 0);
        assert!(samples.last().unwrap().abs() < 40);
    }
}
