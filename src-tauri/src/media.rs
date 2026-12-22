//! Decodes song audio (WAV, MP3, M4A/AAC, FLAC, OGG) to interleaved f32 with symphonia.

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub struct Pcm {
    pub data: Vec<f32>,
    pub channels: u32,
    pub rate: u32,
    pub alternate: Vec<f32>,
    pub video: Option<crate::ktv::Video>,
}

pub const AUDIO_EXT: &[&str] = &["wav", "mp3", "m4a", "aac", "mp4", "flac", "ogg"];
pub const LIST_EXT: &[&str] = &["wav", "mp3", "m4a", "flac", "ogg"];
pub const VIDEO_EXT: &[&str] = &["mp4", "m4v", "mov", "webm"];
pub const IMAGE_EXT: &[&str] = &["jpg", "jpeg", "png", "webp"];

/// `cancelled` is polled between packets so a skipped song stops decoding right away.
pub fn decode(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Pcm, String> {
    if has_ext(path, crate::ktv::EXT) {
        return crate::ktv::decode(path, cancelled);
    }
    let name = path.display().to_string();
    let file = File::open(path).map_err(|e| format!("打不開 {name}：{e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("看不懂這個音訊格式（{name}）：{e}"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| format!("{name} 沒有音軌"))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("不支援這個編碼（{name}）：{e}"))?;
    let mut rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut channels = track.codec_params.channels.map(|c| c.count() as u32).unwrap_or(0);
    let mut data = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;
    loop {
        if cancelled() {
            return Err(String::new());
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(format!("讀取 {name} 失敗：{e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(Error::DecodeError(_)) => continue, // skip a damaged frame
            Err(e) => return Err(format!("解碼 {name} 失敗：{e}")),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        channels = spec.channels.count() as u32;
        let b = buf.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
        if b.capacity() < decoded.capacity() {
            *b = SampleBuffer::new(decoded.capacity() as u64, spec);
        }
        b.copy_interleaved_ref(decoded);
        data.extend_from_slice(b.samples());
    }
    if data.is_empty() || channels == 0 || rate == 0 {
        return Err(format!("{name} 沒有可播放的聲音"));
    }
    Ok(Pcm { data, channels, rate, alternate: Vec::new(), video: None })
}

pub fn has_ext(p: &Path, list: &[&str]) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| list.iter().any(|x| x.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}
