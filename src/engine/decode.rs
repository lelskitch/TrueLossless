// Thin wrapper over Symphonia: open a file, hand out samples chunk by chunk.
// Integer audio stays integer (left-aligned in i32) so bit depth can be checked exactly.

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::GenericAudioBufferRef;
use symphonia::core::codecs::audio::well_known::*;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

pub struct StreamInfo {
    pub sample_rate: u32,
    pub channels: usize,
    // bit depth claimed by the header
    pub bits: Option<u32>,
    pub codec: String,
    pub total_frames: Option<u64>,
}

// one decoded block, interleaved
pub enum Chunk<'a> {
    // left-aligned: a 16 bit sample sits in the top 16 bits
    Int(&'a [i32]),
    Float(&'a [f64]),
}

pub enum OpenError {
    // container fine but codec is lossy (eg AAC in .m4a)
    NotLossless,
    Failed(String),
}

pub struct Decoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    ints: Vec<i32>,
    floats: Vec<f64>,
    pub info: StreamInfo,
    pub bad_packets: u32,
}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        let fail = |e: &dyn std::fmt::Display| OpenError::Failed(e.to_string());
        let file = File::open(path).map_err(|e| fail(&e))?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| fail(&e))?;

        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| fail(&"no audio track"))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| fail(&"no audio parameters"))?;

        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default().verify(true))
            // only lossless-ish decoders are built in, so anything else lands here
            .map_err(|e| match params.codec {
                CODEC_ID_AAC | CODEC_ID_MP3 | CODEC_ID_OPUS | CODEC_ID_VORBIS => {
                    OpenError::NotLossless
                }
                _ => fail(&e),
            })?;

        let sample_rate = params.sample_rate.ok_or_else(|| fail(&"unknown sample rate"))?;
        let channels = params.channels.as_ref().map_or(0, |c| c.count());
        if channels == 0 || sample_rate == 0 {
            return Err(fail(&"header has no channels or sample rate"));
        }
        // ALAC keeps its bit depth in the "magic cookie", 6th byte
        let alac_bits = (params.codec == CODEC_ID_ALAC)
            .then(|| params.extra_data.as_ref()?.get(5).map(|&b| u32::from(b)))
            .flatten()
            .filter(|b| matches!(b, 16 | 20 | 24 | 32));
        let info = StreamInfo {
            sample_rate,
            channels,
            bits: params.bits_per_coded_sample.or(params.bits_per_sample).or(alac_bits),
            codec: decoder.codec_info().long_name.to_string(),
            total_frames: track.num_frames,
        };
        let track_id = track.id;
        Ok(Decoder {
            format,
            decoder,
            track_id,
            ints: Vec::new(),
            floats: Vec::new(),
            info,
            bad_packets: 0,
        })
    }

    // None when the file is done
    pub fn next_chunk(&mut self) -> Result<Option<Chunk<'_>>, String> {
        let is_float = loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => return Ok(None),
                // truncated file, take what we got
                Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(None);
                }
                Err(e) => return Err(e.to_string()),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    if buf.frames() == 0 {
                        continue;
                    }
                    let float = matches!(
                        buf,
                        GenericAudioBufferRef::F32(_) | GenericAudioBufferRef::F64(_)
                    );
                    if float {
                        buf.copy_to_vec_interleaved::<f64>(&mut self.floats);
                    } else {
                        buf.copy_to_vec_interleaved::<i32>(&mut self.ints);
                    }
                    break float;
                }
                Err(Error::DecodeError(_)) | Err(Error::IoError(_)) => {
                    self.bad_packets += 1;
                    // give up on garbage instead of spinning through it
                    if self.bad_packets > 2000 {
                        return Err("too many damaged blocks".into());
                    }
                }
                Err(e) => return Err(e.to_string()),
            }
        };
        Ok(Some(if is_float {
            Chunk::Float(&self.floats)
        } else {
            Chunk::Int(&self.ints)
        }))
    }

    // FLAC carries an MD5 of the audio, Some(false) = file is damaged/altered
    pub fn checksum_ok(&mut self) -> Option<bool> {
        self.decoder.finalize().verify_ok
    }
}
