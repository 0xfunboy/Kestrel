//! WASAPI streams are owned and dropped on their worker threads. Stop first
//! invalidates the callbacks, so delayed startup cannot revive an old session.

use kestrel_protocol::{tr, tr_format};
use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream};
use tokio::sync::mpsc::{Sender, error::TrySendError};

const MIC_RATE: u32 = 16_000;
const SPEAKER_RATE: u32 = 24_000;
const MAX_BUFFER: usize = SPEAKER_RATE as usize * 15;

type Queue = Arc<Mutex<VecDeque<i16>>>;

#[derive(Default)]
pub struct WasapiAudio {
    mic: Mutex<Option<Worker>>,
    speaker: Mutex<Option<(Worker, Queue)>>,
}

#[derive(Default)]
struct Worker(Arc<AtomicBool>);

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn play(stream: Stream, stop: &AtomicBool) -> Result<Stream, String> {
    if stop.load(Ordering::Acquire) {
        return Err(tr!("Audio startup cancelled.", "Avvio audio annullato.").into());
    }
    stream.play().map_err(|e| {
        tr_format!(
            "Audio playback or recording is unavailable ({e})",
            "Riproduzione o registrazione audio non disponibile ({e})"
        )
    })?;
    Ok(stream)
}

fn run(stream: Stream, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(stream);
}

impl WasapiAudio {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_mic(
        &self,
        device: &str,
        pcm_tx: Sender<Vec<i16>>,
        level_tx: Sender<f32>,
    ) -> Result<(), String> {
        self.start_capture(device.to_owned(), move |pcm, level| {
            let _ = level_tx.try_send(level);
            !matches!(pcm_tx.try_send(pcm), Err(TrySendError::Closed(_)))
        })
    }

    fn start_capture(
        &self,
        device: String,
        emit: impl FnMut(Vec<i16>, f32) -> bool + Send + 'static,
    ) -> Result<(), String> {
        let worker = Worker::default();
        let stop = worker.0.clone();
        let startup = stop.clone();
        *self.mic.lock().unwrap() = Some(worker);
        let (ready, status) = mpsc::channel();
        std::thread::Builder::new()
            .name("kestrel-mic".into())
            .spawn(move || {
                match microphone(&device, emit, stop.clone()).and_then(|stream| play(stream, &stop))
                {
                    Ok(stream) => {
                        if ready.send(Ok(())).is_ok() {
                            run(stream, &stop);
                        }
                    }
                    Err(e) => {
                        let _ = ready.send(Err(e));
                    }
                }
            })
            .map_err(|e| {
                tr_format!(
                    "Cannot start the microphone worker ({e})",
                    "Impossibile avviare il microfono ({e})"
                )
            })?;
        match status.recv_timeout(Duration::from_secs(5)) {
            Ok(ready) => ready,
            Err(_) => {
                startup.store(true, Ordering::Release);
                Err(tr!(
                    "The microphone failed to start or timed out.",
                    "Il microfono non si è avviato o non ha risposto in tempo."
                )
                .into())
            }
        }
    }

    pub fn stop_mic(&self) {
        self.mic.lock().unwrap().take();
    }

    pub fn push_speaker_pcm24k(&self, samples: &[i16]) {
        if samples.is_empty() {
            return;
        }
        let mut current = self.speaker.lock().unwrap();
        if current
            .as_ref()
            .is_none_or(|(worker, _)| worker.0.load(Ordering::Acquire))
        {
            let worker = Worker::default();
            let stop = worker.0.clone();
            let queue = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_BUFFER)));
            let buffer = queue.clone();
            let result = std::thread::Builder::new()
                .name("kestrel-speaker".into())
                .spawn(move || {
                    match speaker(buffer, stop.clone()).and_then(|s| play(s, &stop)) {
                        Ok(stream) => run(stream, &stop),
                        Err(e) => tracing::warn!(
                            "{}",
                            tr_format!(
                                "Audio output is unavailable ({e})",
                                "Uscita audio non disponibile ({e})"
                            )
                        ),
                    }
                    stop.store(true, Ordering::Release);
                });
            if let Err(e) = result {
                tracing::warn!(
                    "{}",
                    tr_format!(
                        "Cannot start audio playback ({e})",
                        "Impossibile avviare la riproduzione audio ({e})"
                    )
                );
                return;
            }
            *current = Some((worker, queue));
        }
        if let Some((_, queue)) = current.as_ref() {
            let mut queue = queue.lock().unwrap();
            let space = MAX_BUFFER.saturating_sub(queue.len());
            queue.extend(samples.iter().copied().take(space));
        }
    }

    pub fn clear_speaker(&self) {
        self.speaker.lock().unwrap().take();
    }

    pub fn speaker_pending(&self) -> Result<bool, String> {
        let state = self.speaker.lock().unwrap();
        let (worker, queue) = state.as_ref().ok_or(tr!(
            "Audio output has not started.",
            "Uscita audio non avviata"
        ))?;
        if worker.0.load(Ordering::Acquire) {
            return Err(tr!(
                "The output device is not responding.",
                "Il dispositivo di uscita non risponde"
            )
            .into());
        }
        Ok(!queue.lock().unwrap().is_empty())
    }
}

pub fn test_tone() -> Vec<i16> {
    let frames = SPEAKER_RATE as usize * 160 / 1000;
    let fade = SPEAKER_RATE as f32 * 0.02;
    (0..frames)
        .map(|i| {
            let gain = (i.min(frames - 1 - i) as f32 / fade).min(1.0);
            let phase = std::f32::consts::TAU * 520.0 * i as f32 / SPEAKER_RATE as f32;
            (512.0 * gain * phase.sin()).round() as i16
        })
        .collect()
}

pub fn list_microphones() -> Result<Vec<String>, String> {
    let mut names: Vec<_> = cpal::default_host()
        .input_devices()
        .map_err(|_| {
            tr!(
                "Cannot list available microphones.",
                "Impossibile leggere i microfoni disponibili"
            )
        })?
        .filter_map(|d| d.name().ok())
        .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

fn input_device(name: &str) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if name.is_empty() {
        return host.default_input_device().ok_or(
            tr!(
                "No default microphone is available.",
                "Nessun microfono predefinito disponibile"
            )
            .into(),
        );
    }
    let mut matching = host
        .input_devices()
        .map_err(|_| {
            tr!(
                "Cannot list audio input devices.",
                "Impossibile leggere i dispositivi di ingresso"
            )
        })?
        .filter(|d| d.name().as_deref().ok() == Some(name));
    let device = matching.next().ok_or(
        tr!("The selected microphone is unavailable. Reconnect it or choose another one in Models and voice.", "Microfono selezionato non disponibile. Ricollegalo o cambialo in Modelli e voce."),
    )?;
    if matching.next().is_some() {
        return Err(tr!(
            "Several microphones have this name. Select the Windows default.",
            "Ci sono più microfoni con questo nome. Seleziona il predefinito di Windows."
        )
        .into());
    }
    Ok(device)
}

fn microphone(
    device_name: &str,
    mut emit: impl FnMut(Vec<i16>, f32) -> bool + Send + 'static,
    stop: Arc<AtomicBool>,
) -> Result<Stream, String> {
    let device = input_device(device_name)?;
    let cfg = device.default_input_config().map_err(|e| {
        tr_format!(
            "Cannot read the microphone configuration ({e})",
            "Impossibile leggere la configurazione del microfono ({e})"
        )
    })?;
    let format = cfg.sample_format();
    let config: cpal::StreamConfig = cfg.into();
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    if channels == 0 || rate == 0 {
        return Err(tr!(
            "Invalid microphone configuration",
            "Configurazione del microfono non valida"
        )
        .into());
    }
    let mut resampler = Resampler::default();
    let on_error = {
        let stop = stop.clone();
        move |err| {
            stop.store(true, Ordering::Release);
            tracing::warn!(
                "{}",
                tr_format!(
                    "Microphone stream error ({err})",
                    "Errore nel flusso audio del microfono ({err})"
                )
            );
        }
    };
    macro_rules! input {
        ($sample:ty) => {
            device.build_input_stream(
                &config,
                move |data: &[$sample], _| {
                    if stop.load(Ordering::Acquire) {
                        return;
                    }
                    let (samples, level) = resampler.convert(data, channels, rate);
                    if !samples.is_empty() && !stop.load(Ordering::Acquire) && !emit(samples, level)
                    {
                        stop.store(true, Ordering::Release);
                    }
                },
                on_error,
                None,
            )
        };
    }
    match format {
        SampleFormat::F32 => input!(f32),
        SampleFormat::I16 => input!(i16),
        SampleFormat::I32 => input!(i32),
        _ => {
            return Err(tr_format!(
                "Unsupported microphone format {format:?}",
                "Formato del microfono non supportato ({format:?})"
            ));
        }
    }
    .map_err(|e| {
        tr_format!(
            "Cannot create the microphone stream ({e})",
            "Impossibile creare il flusso audio del microfono ({e})"
        )
    })
}

// Keep the fractional source position across callbacks. Rounding each packet
// independently loses speech samples on common 44.1 kHz devices.
#[derive(Default)]
struct Resampler {
    phase: u64,
    previous: Option<f32>,
}

impl Resampler {
    fn convert<T: SizedSample>(&mut self, data: &[T], channels: usize, rate: u32) -> (Vec<i16>, f32)
    where
        f32: FromSample<T>,
    {
        let frames = data.len() / channels;
        let mut samples = Vec::with_capacity((frames * MIC_RATE as usize).div_ceil(rate as usize));
        let mut power = 0.;
        let increment = MIC_RATE as u64;
        for frame in data.chunks_exact(channels) {
            let s = frame.iter().map(|&s| s.to_sample::<f32>()).sum::<f32>() / channels as f32;
            power += s * s;
            let prev = self.previous.replace(s).unwrap_or(s);
            self.phase += increment;
            while self.phase >= rate as u64 {
                self.phase -= rate as u64;
                let fraction = self.phase as f32 / increment as f32;
                let sample = s + (prev - s) * fraction;
                samples.push((sample.clamp(-1., 1.) * 32767.).round() as i16);
            }
        }
        (
            samples,
            ((power / frames.max(1) as f32).sqrt() * 4.5).clamp(0., 1.),
        )
    }
}

fn speaker(queue: Queue, stop: Arc<AtomicBool>) -> Result<Stream, String> {
    let device = cpal::default_host().default_output_device().ok_or(tr!(
        "No audio output device found.",
        "Nessun dispositivo di uscita audio trovato."
    ))?;
    let cfg = device.default_output_config().map_err(|e| {
        tr_format!(
            "Cannot read the audio output configuration ({e})",
            "Impossibile leggere la configurazione dell’uscita audio ({e})"
        )
    })?;
    let format = cfg.sample_format();
    let config: cpal::StreamConfig = cfg.into();
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    if channels == 0 || rate == 0 {
        return Err(tr!(
            "Invalid audio output configuration",
            "Configurazione dell’uscita audio non valida"
        )
        .into());
    }
    let on_error = {
        let stop = stop.clone();
        move |err| {
            stop.store(true, Ordering::Release);
            tracing::warn!(
                "{}",
                tr_format!(
                    "Audio output stream error ({err})",
                    "Errore nel flusso audio in uscita ({err})"
                )
            );
        }
    };
    let mut phase = 0_u64;
    macro_rules! output {
        ($sample:ty) => {
            device.build_output_stream(
                &config,
                move |data: &mut [$sample], _| {
                    data.fill(<$sample>::default());
                    if !stop.load(Ordering::Acquire)
                        && let Ok(mut queue) = queue.try_lock()
                    {
                        render(data, channels, rate, &mut phase, &mut queue);
                    }
                },
                on_error,
                None,
            )
        };
    }
    match format {
        SampleFormat::F32 => output!(f32),
        SampleFormat::I16 => output!(i16),
        SampleFormat::I32 => output!(i32),
        _ => {
            return Err(tr_format!(
                "Unsupported audio output format {format:?}",
                "Formato dell’uscita audio non supportato ({format:?})"
            ));
        }
    }
    .map_err(|e| {
        tr_format!(
            "Cannot create the audio output stream ({e})",
            "Impossibile creare il flusso audio in uscita ({e})"
        )
    })
}

fn render<T: SizedSample + FromSample<f32>>(
    out: &mut [T],
    channels: usize,
    rate: u32,
    phase: &mut u64,
    queue: &mut VecDeque<i16>,
) {
    for frame in out.chunks_exact_mut(channels) {
        let Some(&first) = queue.front() else {
            *phase = 0;
            break;
        };
        let second = queue.get(1).copied().unwrap_or(first);
        let value = first as f32 + (second as f32 - first as f32) * *phase as f32 / rate as f32;
        frame.fill(T::from_sample(value / 32768.));
        *phase += SPEAKER_RATE as u64;
        while *phase >= rate as u64 {
            *phase -= rate as u64;
            queue.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    // Keep both a harness opt-in and a separate consent flag. Never capture
    // during an ordinary test run or when running unrelated ignored tests.
    #[test]
    #[ignore = "opens the default mic briefly, then plays a quiet 160 ms tone"]
    fn physical_audio() -> Result<(), String> {
        if std::env::var("KESTREL_TEST_AUDIO").as_deref() != Ok("1") {
            return Err("Set KESTREL_TEST_AUDIO=1 to test local microphone and output".into());
        }
        let audio = WasapiAudio::new();
        let mic = check_microphone(&audio);
        audio.stop_mic();
        let output = check_output(&audio);
        audio.clear_speaker();
        if let Err(e) = &mic {
            eprintln!("Microphone test failed: {e}");
        }
        if let Err(e) = &output {
            eprintln!("Output test failed: {e}");
        }
        mic.and(output)
    }

    fn check_microphone(audio: &WasapiAudio) -> Result<(), String> {
        let (pcm_tx, mut pcm_rx) = tokio::sync::mpsc::channel(16);
        let (level_tx, mut levels) = tokio::sync::mpsc::channel(16);
        let name = std::env::var("KESTREL_TEST_MICROPHONE").unwrap_or_default();
        audio.start_mic(&name, pcm_tx, level_tx)?;
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut count = 0;
        let mut max_level = 0.0_f32;
        let mut level_count = 0;
        while Instant::now() < deadline && count < MIC_RATE as usize / 2 {
            while let Ok(samples) = pcm_rx.try_recv() {
                count += samples.len();
            }
            while let Ok(level) = levels.try_recv() {
                if !(0.0..=1.0).contains(&level) {
                    return Err("Invalid microphone level".into());
                }
                max_level = max_level.max(level);
                level_count += 1;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        audio.stop_mic();
        let deadline = Instant::now() + Duration::from_secs(1);
        while (!pcm_rx.is_closed() || !levels.is_closed()) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("Mic: {count} mono samples at {MIC_RATE} Hz, peak meter {max_level:.4}");
        if !pcm_rx.is_closed() || !levels.is_closed() {
            return Err("Microphone did not stop".into());
        }
        if count < MIC_RATE as usize / 2 || level_count == 0 {
            return Err("Insufficient microphone samples within 2 seconds".into());
        }
        if max_level == 0.0 {
            eprintln!("Microphone stream active but silent. Speech capture is unverified.");
        }
        Ok(())
    }

    fn check_output(audio: &WasapiAudio) -> Result<(), String> {
        // 520 Hz at ~ -36 dBFS peak, 20 ms linear fades on both edges.
        let tone = test_tone();
        let frames = tone.len();
        audio.push_speaker_pcm24k(&tone);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if !audio.speaker_pending()? {
                // Allow the hardware buffer to play the last ramp before stopping.
                std::thread::sleep(Duration::from_millis(150));
                println!("Output: {frames} mono samples at {SPEAKER_RATE} Hz consumed by WASAPI");
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("Output buffer did not drain within 5 seconds".into())
    }

    #[test]
    fn mic_resampling_preserves_time_and_phase_across_packets() {
        let source: Vec<f32> = (0..44100).map(|i| (i as f32 * 0.1).sin()).collect();
        let mut sampler = Resampler::default();
        let mut output = Vec::new();
        for packet in source.chunks(257) {
            output.extend(sampler.convert(packet, 1, 44100).0);
        }
        assert_eq!(output.len(), 16_000);
        assert_eq!(output, Resampler::default().convert(&source, 1, 44100).0);
    }

    #[test]
    fn stereo_mic_downmixes_to_mono_pcm16() {
        let (pcm, level) = Resampler::default().convert(&[0.5_f32, -0.5, 1., 1.], 2, 16000);
        assert_eq!(pcm, [0, i16::MAX]);
        assert_eq!(level, 1.);
    }

    #[test]
    fn stereo_playback_interpolates_and_consumes_only_once_per_frame() {
        let mut q = VecDeque::from([0, 16384]);
        let mut out = [0_f32; 10];
        render(&mut out, 2, 48000, &mut 0, &mut q);
        assert_eq!(out, [0., 0., 0.25, 0.25, 0.5, 0.5, 0.5, 0.5, 0., 0.]);
        assert!(q.is_empty());
    }

    #[test]
    fn replacing_worker_cancels_the_old_callbacks() {
        let audio = WasapiAudio::new();
        let first = Worker::default();
        let cancelled = first.0.clone();
        *audio.mic.lock().unwrap() = Some(first);
        let next = Worker::default();
        let second = next.0.clone();
        *audio.mic.lock().unwrap() = Some(next);
        assert!(cancelled.load(Ordering::Acquire));
        assert!(!second.load(Ordering::Acquire));
        audio.stop_mic();
        assert!(second.load(Ordering::Acquire));
    }
}
