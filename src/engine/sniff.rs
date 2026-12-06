// Peek at the first bytes: what is this file REALLY, whatever the name says.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Flac,
    /// RIFF/RF64 wave, carries the format tag from the fmt chunk
    Wave(u16),
    Aiff,
    Caf,
    Mp4,
    Mp3,
    AdtsAac,
    Ogg,
    /// real format, just not one we read yet
    Unsupported(&'static str),
    Unknown,
}

pub fn sniff(path: &Path) -> io::Result<Kind> {
    let mut file = File::open(path)?;
    let mut start = 0u64;
    let mut head = [0u8; 4096];
    let mut len = read_at(&mut file, start, &mut head)?;

    // skip any ID3v2 tags glued on the front (some FLACs have them too)
    for _ in 0..4 {
        if len < 10 || &head[..3] != b"ID3" {
            break;
        }
        // size is "syncsafe": 7 bits per byte
        let size = head[6..10].iter().fold(0u64, |acc, &b| (acc << 7) | u64::from(b & 0x7F));
        let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
        start += 10 + size + footer;
        len = read_at(&mut file, start, &mut head)?;
    }

    if len < 12 {
        return Ok(Kind::Unknown);
    }
    let kind = match &head[..4] {
        b"fLaC" => Kind::Flac,
        b"RIFF" | b"RF64" | b"BW64" if &head[8..12] == b"WAVE" => {
            Kind::Wave(wave_format_tag(&mut file, start)?)
        }
        b"FORM" if &head[8..12] == b"AIFF" || &head[8..12] == b"AIFC" => Kind::Aiff,
        b"caff" => Kind::Caf,
        b"OggS" => Kind::Ogg,
        b"wvpk" => Kind::Unsupported("WavPack"),
        b"MAC " => Kind::Unsupported("Monkey's Audio"),
        b"TTA1" => Kind::Unsupported("TTA"),
        b"DSD " | b"FRM8" => Kind::Unsupported("DSD"),
        _ if &head[4..8] == b"ftyp" => Kind::Mp4,
        _ => {
            // mp3s often have zero padding before the first frame
            let skip = head[..len].iter().position(|&b| b != 0).unwrap_or(len);
            mpeg_kind(&head[skip..len]).unwrap_or(Kind::Unknown)
        }
    };
    Ok(kind)
}

fn read_at(file: &mut File, pos: u64, buf: &mut [u8]) -> io::Result<usize> {
    file.seek(SeekFrom::Start(pos))?;
    let mut got = 0;
    while got < buf.len() {
        match file.read(&mut buf[got..])? {
            0 => break,
            n => got += n,
        }
    }
    Ok(got)
}

/// walk the RIFF chunks until "fmt ", pull out the codec number
fn wave_format_tag(file: &mut File, start: u64) -> io::Result<u16> {
    let mut pos = start + 12;
    for _ in 0..64 {
        let mut chunk = [0u8; 8];
        if read_at(file, pos, &mut chunk)? < 8 {
            break;
        }
        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        if &chunk[..4] == b"fmt " {
            let mut fmt = [0u8; 40];
            let got = read_at(file, pos + 8, &mut fmt[..(size.min(40) as usize)])?;
            if got < 2 {
                break;
            }
            let mut tag = u16::from_le_bytes([fmt[0], fmt[1]]);
            // WAVE_FORMAT_EXTENSIBLE hides the real tag further in
            if tag == 0xFFFE && got >= 26 {
                tag = u16::from_le_bytes([fmt[24], fmt[25]]);
            }
            return Ok(tag);
        }
        pos += 8 + size + (size & 1);
    }
    Ok(0)
}

// MPEG audio or ADTS AAC frame sync
fn mpeg_kind(b: &[u8]) -> Option<Kind> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xE0 != 0xE0 {
        return None;
    }
    if (b[1] >> 1) & 3 == 0 {
        return (b[1] & 0xF6 == 0xF0).then_some(Kind::AdtsAac);
    }
    let bitrate_index = b[2] >> 4;
    let rate_index = (b[2] >> 2) & 3;
    (bitrate_index != 0 && bitrate_index != 15 && rate_index != 3).then_some(Kind::Mp3)
}
