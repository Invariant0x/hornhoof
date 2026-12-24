//! What is said in a recording, heard on this machine: a child of this program decodes and recognizes it, so that a
//! crash or a full memory ends the child and never the server.

use std::{
    env,
    ffi::{c_int, c_void},
    fs::File,
    io,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc::{Sender, channel},
    thread,
    time::Duration,
};
use symphonia::core::{
    codecs::{audio::AudioDecoderOptions, registry::CodecRegistry},
    errors::Error,
    formats::{FormatOptions, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::MetadataOptions,
};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters,
    whisper_rs_sys::{whisper_context, whisper_state},
};

/// The first argument of the child.
pub const WORKER_ARG: &str = "recognize";

/// The most the child may take for itself.
const MEMORY: &str = "--data=1073741824";

/// A recognition that hangs is ended, so that no letter is held for good: far above what the work takes, which is a
/// few seconds for each of the recording on a slow machine.
const BOUND: u64 = 300;
const FOR_A_SECOND: u64 = 30;

/// The model hears through a window of 1500 steps of 20 ms, and a second of speech cost as much as half a minute. A
/// recording gets a window of its own length and 5 s to spare, never under 15 s: below that words begin to change.
const WINDOW: usize = 1500;
const LEAST: usize = 768;
const SPARE: usize = 256;

/// The words of `audio`, on one line; empty where nothing was said.
pub fn recognize(model: &Path, audio: File) -> io::Result<String> {
    let out = Command::new("nice")
        .args(["-n", "19", "prlimit", MEMORY, "--"])
        .arg(env::current_exe()?)
        .arg(WORKER_ARG)
        .arg(model)
        .stdin(audio)
        // It reads a stranger's file in C: nothing of the server's environment is its to see.
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        // The library tells of every step there, and nothing said may reach the log.
        .stderr(Stdio::null())
        .output()?;
    if !out.status.success() {
        let why = format!("the recognition ended with {}", out.status);
        return Err(io::Error::other(why));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The child: the model is named by the second argument, the recording is its input.
pub fn run_worker() -> io::Result<()> {
    // A machine that runs out of memory ends this process before any other.
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    let model = env::args_os()
        .nth(2)
        .ok_or_else(|| io::Error::other("no model"))?;
    let length = watch();
    // Opened anew, so that it can be read from any place: a telephone's recording has its index at the end.
    let audio = File::open("/dev/stdin")?;
    let samples = decode(audio).map_err(io::Error::other)?;
    let _ = length.send(samples.len() as u64 / 16_000);
    let text = hear(Path::new(&model), &samples).map_err(io::Error::other)?;
    println!("{text}");
    Ok(())
}

/// Ends this process when the work takes too long: the decoding within `BOUND`, the rest within a bound that grows
/// with the length of the recording, which is told here.
fn watch() -> Sender<u64> {
    let (length, told) = channel();
    thread::spawn(move || {
        if let Ok(seconds) = told.recv_timeout(Duration::from_secs(BOUND)) {
            thread::sleep(Duration::from_secs(BOUND + FOR_A_SECOND * seconds));
        }
        std::process::exit(2);
    });
    length
}

/// Mono samples at 16 kHz, what the model hears.
fn decode(audio: File) -> Result<Vec<f32>, Error> {
    let stream = MediaSourceStream::new(Box::new(audio), Default::default());
    let mut format = symphonia::default::get_probe().probe(
        &Hint::new(),
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Error::Unsupported("no audio track"))?;
    let id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(Error::Unsupported("no audio codec"))?;
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
    let mut decoder = codecs.make_audio_decoder(params, &AudioDecoderOptions::default())?;
    let (mut mono, mut rate, mut buffer) = (Vec::new(), 16_000, Vec::<f32>::new());
    while let Some(packet) = format.next_packet()? {
        if packet.track_id != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(_)) => continue,
            Err(error) => return Err(error),
        };
        rate = decoded.spec().rate() as usize;
        let channels = decoded.spec().channels().count();
        buffer.resize(decoded.samples_interleaved(), 0.0);
        decoded.copy_to_slice_interleaved(&mut buffer);
        mono.extend(
            buffer
                .chunks(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
    }
    Ok(resample(&mono, rate))
}

/// From `rate` to 16 kHz: each sample out is the mean of those it covers.
fn resample(samples: &[f32], rate: usize) -> Vec<f32> {
    let count = samples.len() * 16_000 / rate;
    (0..count)
        .map(|i| {
            let from = i * rate / 16_000;
            let to = ((i + 1) * rate / 16_000).clamp(from + 1, samples.len());
            samples[from..to].iter().sum::<f32>() / (to - from) as f32
        })
        .collect()
}

/// The language is the model's to find.
fn hear(model: &Path, samples: &[f32]) -> Result<String, whisper_rs::WhisperError> {
    let context = WhisperContext::new_with_params(model, WhisperContextParameters::default())?;
    let mut state = context.create_state()?;
    // The language is looked for through the window of the call before, so one call that hears nothing sets it: else
    // that look takes the whole window and half of the time.
    let mut first = params("en", window(samples.len()));
    // SAFETY: the callback touches nothing it is given.
    unsafe { first.set_start_encoder_callback(Some(stop_before_hearing)) };
    state.full(first, samples)?;
    state.full(params("auto", window(samples.len())), samples)?;
    let mut text = String::new();
    for segment in state.as_iter() {
        text.push_str(spoken(&segment.to_str_lossy()?));
    }
    Ok(text)
}

/// The model names what is not speech in brackets (`[BLANK_AUDIO]`, `(music)`): a whole segment of that is no words.
fn spoken(segment: &str) -> &str {
    let said = segment.trim();
    let noted = [('[', ']'), ('(', ')')]
        .iter()
        .any(|&(open, close)| said.starts_with(open) && said.ends_with(close));
    if noted { "" } else { segment }
}

fn window(samples: usize) -> c_int {
    (samples / 320 + SPARE).clamp(LEAST, WINDOW) as c_int
}

unsafe extern "C" fn stop_before_hearing(
    _: *mut whisper_context,
    _: *mut whisper_state,
    _: *mut c_void,
) -> bool {
    false
}

fn params(language: &'static str, window: c_int) -> FullParams<'static, 'static> {
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some(language));
    params.set_audio_ctx(window);
    // A ship of a core and a half is told of one, and two threads are a third faster there.
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    params.set_n_threads(cores.clamp(2, 4) as i32);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_silent_recording_has_no_words() {
        for noted in [" [BLANK_AUDIO]", " (music)"] {
            assert_eq!(super::spoken(noted), "");
        }
        assert_eq!(
            super::spoken(" Hire a tester (today)."),
            " Hire a tester (today)."
        );
    }

    #[test]
    fn a_recording_is_brought_to_the_rate_the_model_hears() {
        let second: Vec<f32> = vec![0.5; 48_000];
        let heard = super::resample(&second, 48_000);
        assert_eq!((heard.len(), heard[0]), (16_000, 0.5));
        assert_eq!(super::resample(&[0.1, 0.2], 16_000), [0.1, 0.2]);
    }

    #[test]
    fn a_short_recording_is_heard_through_a_short_window() {
        let seconds = |n: usize| super::window(n * 16_000);
        assert_eq!((seconds(1), seconds(10), seconds(16)), (768, 768, 1056));
        assert_eq!((seconds(25), seconds(600)), (1500, 1500));
    }
}
