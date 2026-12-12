use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::models::{EncoderConfig, ItemStatus, MediaProbe, QueueItem, QueueSortMode};

const MAX_MOOV_BYTES: usize = 32 * 1024 * 1024;
const MAX_TOP_BOXES: usize = 256;
const MAX_CACHE_ENTRIES: usize = 25_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeCacheEntry {
    pub size_bytes: u64,
    pub mtime_ms: u64,
    pub probe: MediaProbe,
}

#[derive(Debug, Default)]
pub struct ProbeCache {
    entries: HashMap<String, ProbeCacheEntry>,
    dirty: bool,
}

impl ProbeCache {
    pub fn load(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        let entries = serde_json::from_str::<HashMap<String, ProbeCacheEntry>>(&raw)
            .unwrap_or_default();
        Self {
            entries,
            dirty: false,
        }
    }

    pub fn get(&self, input_path: &str, size_bytes: u64, mtime_ms: u64) -> Option<MediaProbe> {
        if size_bytes == 0 || mtime_ms == 0 {
            return None;
        }
        let key = input_path.to_ascii_lowercase();
        let entry = self.entries.get(&key)?;
        if entry.size_bytes == size_bytes && entry.mtime_ms == mtime_ms {
            Some(entry.probe.clone())
        } else {
            None
        }
    }

    pub fn insert(&mut self, input_path: &str, size_bytes: u64, mtime_ms: u64, probe: MediaProbe) {
        if size_bytes == 0 || mtime_ms == 0 {
            return;
        }
        let key = input_path.to_ascii_lowercase();
        self.entries.insert(
            key,
            ProbeCacheEntry {
                size_bytes,
                mtime_ms,
                probe,
            },
        );
        self.dirty = true;
    }

    pub fn save_if_dirty(&mut self, path: &Path) {
        if !self.dirty {
            return;
        }
        if self.entries.len() > MAX_CACHE_ENTRIES {
            let excess = self.entries.len() - MAX_CACHE_ENTRIES;
            let keys: Vec<String> = self.entries.keys().take(excess).cloned().collect();
            for k in keys {
                self.entries.remove(&k);
            }
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(&self.entries) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, json).is_ok() {
                if fs::rename(&tmp, path).is_err() {
                    let _ = fs::copy(&tmp, path);
                    let _ = fs::remove_file(&tmp);
                }
                self.dirty = false;
            }
        }
    }
}

pub fn file_mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Strictly read-only, in-process ISO-BMFF (.mp4 / .m4v / .mov) header parser.
/// Never modifies files and seeks past `mdat` without reading media payloads.
/// Returns `None` for non-MP4 files or any ambiguous/fragmented container so `ffprobe` handles it.
pub fn try_fast_probe_mp4(path: &Path, size_bytes: u64) -> Option<MediaProbe> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    if !matches!(ext.as_str(), "mp4" | "m4v" | "mov") {
        return None;
    }

    let mut file = File::open(path).ok()?;
    let file_len = if size_bytes > 0 {
        size_bytes
    } else {
        file.metadata().ok()?.len()
    };
    if file_len < 16 {
        return None;
    }

    let mut offset: u64 = 0;
    let mut header = [0u8; 8];
    let mut boxes_seen = 0usize;

    while offset + 8 <= file_len && boxes_seen < MAX_TOP_BOXES {
        boxes_seen += 1;
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut header).ok()?;
        let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as u64;
        let fourcc = [header[4], header[5], header[6], header[7]];

        if offset == 0
            && !matches!(
                &fourcc,
                b"ftyp" | b"moov" | b"mdat" | b"free" | b"skip" | b"wide" | b"pnot"
            )
        {
            return None;
        }

        let (box_size, header_len) = if size32 == 1 {
            if offset + 16 > file_len {
                return None;
            }
            let mut ext_sz = [0u8; 8];
            file.read_exact(&mut ext_sz).ok()?;
            (u64::from_be_bytes(ext_sz), 16u64)
        } else if size32 == 0 {
            (file_len.saturating_sub(offset), 8u64)
        } else {
            (size32, 8u64)
        };

        if box_size < header_len {
            return None;
        }
        let payload_len = box_size - header_len;
        let next_offset = offset.checked_add(box_size)?;

        if &fourcc == b"moov" {
            if payload_len == 0 || payload_len as usize > MAX_MOOV_BYTES {
                return None;
            }
            if offset + header_len + payload_len > file_len {
                return None;
            }
            let mut moov = vec![0u8; payload_len as usize];
            file.read_exact(&mut moov).ok()?;
            return parse_moov_bytes(&moov, file_len);
        }

        if size32 == 0 || next_offset <= offset {
            break;
        }
        offset = next_offset;
    }

    None
}

struct BoxSlice<'a> {
    fourcc: [u8; 4],
    payload: &'a [u8],
}

fn iter_boxes(data: &[u8]) -> Vec<BoxSlice<'_>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let size32 = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let fourcc = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
        let (box_size, header_len) = if size32 == 1 {
            if pos + 16 > data.len() {
                break;
            }
            let sz64 = u64::from_be_bytes([
                data[pos + 8],
                data[pos + 9],
                data[pos + 10],
                data[pos + 11],
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            if sz64 > data.len() as u64 {
                break;
            }
            (sz64 as usize, 16usize)
        } else if size32 == 0 {
            (data.len() - pos, 8usize)
        } else {
            (size32, 8usize)
        };

        if box_size < header_len || pos + box_size > data.len() {
            break;
        }
        out.push(BoxSlice {
            fourcc,
            payload: &data[pos + header_len..pos + box_size],
        });
        if size32 == 0 {
            break;
        }
        pos += box_size;
    }
    out
}

fn read_u16_be(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32_be(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i32_be(b: &[u8], off: usize) -> Option<i32> {
    let s = b.get(off..off + 4)?;
    Some(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64_be(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off + 8)?;
    Some(u64::from_be_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

fn map_video_fourcc(fc: &[u8; 4]) -> Option<&'static str> {
    match fc {
        b"avc1" | b"avc2" | b"avc3" | b"avc4" => Some("h264"),
        b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => Some("hevc"),
        b"av01" => Some("av1"),
        b"vp09" => Some("vp9"),
        b"vp08" => Some("vp8"),
        b"mp4v" => Some("mpeg4"),
        b"jpeg" | b"mjpa" | b"mjpb" => Some("mjpeg"),
        b"apch" | b"apcn" | b"apcs" | b"apco" | b"ap4h" => Some("prores"),
        _ => None,
    }
}

fn map_audio_fourcc(fc: &[u8; 4]) -> Option<&'static str> {
    match fc {
        b"mp4a" => Some("aac"),
        b"Opus" | b"opus" => Some("opus"),
        b"ac-3" => Some("ac3"),
        b"ec-3" => Some("eac3"),
        b"fLaC" => Some("flac"),
        b"alac" => Some("alac"),
        b".mp3" | b"mp3 " => Some("mp3"),
        b"lpcm" | b"sowt" | b"twos" => Some("pcm_s16le"),
        _ => None,
    }
}

pub(crate) fn parse_moov_bytes(moov: &[u8], file_size_bytes: u64) -> Option<MediaProbe> {
    let mut movie_dur_sec = 0.0f64;
    let mut has_mvex = false;
    let mut encoded_by_squash = false;

    let mut has_video = false;
    let mut video_codec: Option<String> = None;
    let mut width: u32 = 0;
    let mut height: u32 = 0;
    let mut fps: f64 = 0.0;
    let mut max_track_dur_sec = 0.0f64;

    let mut has_audio = false;
    let mut audio_codec: Option<String> = None;
    let mut audio_channels: u16 = 0;
    let mut audio_sample_rate: u32 = 0;

    let mut sub_count = 0usize;
    let mut text_subtitle_indices: Vec<usize> = Vec::new();

    for bx in iter_boxes(moov) {
        match &bx.fourcc {
            b"mvhd" => {
                if let Some(&ver) = bx.payload.first() {
                    if ver == 0 {
                        if let (Some(ts), Some(dur)) = (read_u32_be(bx.payload, 12), read_u32_be(bx.payload, 16)) {
                            if ts > 0 && dur > 0 && dur != u32::MAX {
                                movie_dur_sec = (dur as f64) / (ts as f64);
                            }
                        }
                    } else if ver == 1 {
                        if let (Some(ts), Some(dur)) = (read_u32_be(bx.payload, 20), read_u64_be(bx.payload, 24)) {
                            if ts > 0 && dur > 0 && dur != u64::MAX {
                                movie_dur_sec = (dur as f64) / (ts as f64);
                            }
                        }
                    }
                }
            }
            b"mvex" => {
                has_mvex = true;
            }
            b"udta" => {
                if check_udta_for_squash(bx.payload) {
                    encoded_by_squash = true;
                }
            }
            b"meta" => {
                if check_meta_for_squash(bx.payload) {
                    encoded_by_squash = true;
                }
            }
            b"trak" => {
                let mut tk_w = 0u32;
                let mut tk_h = 0u32;
                let mut rotated_90 = false;
                let mut handler: Option<[u8; 4]> = None;
                let mut track_dur = 0.0f64;
                let mut stsd_codec: Option<[u8; 4]> = None;
                let mut stsd_w = 0u32;
                let mut stsd_h = 0u32;
                let mut stsd_ch = 0u16;
                let mut stsd_sr = 0u32;
                let mut sample_count = 0u64;

                for tbox in iter_boxes(bx.payload) {
                    match &tbox.fourcc {
                        b"tkhd" => {
                            if let Some(&ver) = tbox.payload.first() {
                                let (mat_off, w_off, h_off) = if ver == 0 {
                                    (40usize, 76usize, 80usize)
                                } else if ver == 1 {
                                    (52usize, 88usize, 92usize)
                                } else {
                                    continue;
                                };
                                if let (Some(w), Some(h)) =
                                    (read_u32_be(tbox.payload, w_off), read_u32_be(tbox.payload, h_off))
                                {
                                    tk_w = w >> 16;
                                    tk_h = h >> 16;
                                }
                                if let (Some(a), Some(b), Some(c), Some(d)) = (
                                    read_i32_be(tbox.payload, mat_off),
                                    read_i32_be(tbox.payload, mat_off + 4),
                                    read_i32_be(tbox.payload, mat_off + 12),
                                    read_i32_be(tbox.payload, mat_off + 16),
                                ) {
                                    if a == 0 && d == 0 && (b != 0 || c != 0) {
                                        rotated_90 = true;
                                    }
                                }
                            }
                        }
                        b"mdia" => {
                            for mbox in iter_boxes(tbox.payload) {
                                match &mbox.fourcc {
                                    b"mdhd" => {
                                        if let Some(&ver) = mbox.payload.first() {
                                            if ver == 0 {
                                                if let (Some(ts), Some(dur)) = (
                                                    read_u32_be(mbox.payload, 12),
                                                    read_u32_be(mbox.payload, 16),
                                                ) {
                                                    if ts > 0 && dur > 0 && dur != u32::MAX {
                                                        track_dur = (dur as f64) / (ts as f64);
                                                    }
                                                }
                                            } else if ver == 1 {
                                                if let (Some(ts), Some(dur)) = (
                                                    read_u32_be(mbox.payload, 20),
                                                    read_u64_be(mbox.payload, 24),
                                                ) {
                                                    if ts > 0 && dur > 0 && dur != u64::MAX {
                                                        track_dur = (dur as f64) / (ts as f64);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    b"hdlr" => {
                                        if let Some(h) = mbox.payload.get(8..12) {
                                            handler = Some([h[0], h[1], h[2], h[3]]);
                                        }
                                    }
                                    b"minf" => {
                                        for ibox in iter_boxes(mbox.payload) {
                                            if &ibox.fourcc == b"stbl" {
                                                for sbox in iter_boxes(ibox.payload) {
                                                    match &sbox.fourcc {
                                                        b"stsd" => {
                                                            // 4 bytes version/flags + 4 bytes entry_count
                                                            if sbox.payload.len() >= 16 {
                                                                let entries = iter_boxes(&sbox.payload[8..]);
                                                                if let Some(first) = entries.first() {
                                                                    stsd_codec = Some(first.fourcc);
                                                                    if let (Some(w), Some(h)) = (
                                                                        read_u16_be(first.payload, 24),
                                                                        read_u16_be(first.payload, 26),
                                                                    ) {
                                                                        stsd_w = w as u32;
                                                                        stsd_h = h as u32;
                                                                    }
                                                                    if let Some(ch) = read_u16_be(first.payload, 16) {
                                                                        stsd_ch = ch;
                                                                    }
                                                                    if let Some(sr) = read_u32_be(first.payload, 24) {
                                                                        stsd_sr = sr >> 16;
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        b"stts" => {
                                                            if let Some(cnt) = read_u32_be(sbox.payload, 4) {
                                                                let n = (cnt as usize).min(200_000);
                                                                let mut off = 8usize;
                                                                for _ in 0..n {
                                                                    let Some(sc) = read_u32_be(sbox.payload, off) else {
                                                                        break;
                                                                    };
                                                                    sample_count = sample_count.saturating_add(sc as u64);
                                                                    off += 8;
                                                                }
                                                            }
                                                        }
                                                        _ => {}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => {}
                    }
                }

                if track_dur > max_track_dur_sec {
                    max_track_dur_sec = track_dur;
                }

                match handler.as_ref() {
                    Some(b"vide") if !has_video => {
                        let codec_name = stsd_codec.as_ref().and_then(map_video_fourcc);
                        // Prefer stsd coded pixel dimensions, then apply tkhd 90° rotation if present
                        let (mut w, mut h) = if stsd_w > 0 && stsd_h > 0 {
                            (stsd_w, stsd_h)
                        } else {
                            (tk_w, tk_h)
                        };
                        if rotated_90 && w > 0 && h > 0 {
                            std::mem::swap(&mut w, &mut h);
                        }
                        // Ignore 1-frame attached cover art tracks
                        if sample_count <= 1 && movie_dur_sec > 2.0 && track_dur <= 1.0 {
                            continue;
                        }
                        has_video = true;
                        video_codec = codec_name.map(|s| s.to_string());
                        width = w;
                        height = h;
                        let dur_for_fps = if track_dur > 0.05 { track_dur } else { movie_dur_sec };
                        if sample_count > 1 && dur_for_fps > 0.05 {
                            let calc = (sample_count as f64) / dur_for_fps;
                            if (1.0..=240.0).contains(&calc) {
                                fps = (calc * 1000.0).round() / 1000.0;
                            }
                        }
                    }
                    Some(b"soun") if !has_audio => {
                        has_audio = true;
                        audio_codec = stsd_codec
                            .as_ref()
                            .and_then(map_audio_fourcc)
                            .map(|s| s.to_string());
                        audio_channels = if stsd_ch > 0 && stsd_ch <= 16 { stsd_ch } else { 2 };
                        audio_sample_rate = if (8000..=192000).contains(&stsd_sr) {
                            stsd_sr
                        } else {
                            48000
                        };
                    }
                    Some(b"sbtl") | Some(b"text") => {
                        if matches!(
                            stsd_codec.as_ref(),
                            Some(b"tx3g") | Some(b"text") | Some(b"wvtt") | Some(b"stpp")
                        ) {
                            text_subtitle_indices.push(sub_count);
                        }
                        sub_count += 1;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    let duration_sec = if movie_dur_sec > 0.05 {
        movie_dur_sec
    } else {
        max_track_dur_sec
    };

    if (has_mvex && duration_sec <= 0.05) || duration_sec <= 0.05 {
        return None;
    }
    if has_video && (video_codec.is_none() || width == 0 || height == 0) {
        return None;
    }
    if !has_video && !has_audio {
        return None;
    }

    let bitrate_kbps = ((file_size_bytes as f64 * 8.0 / duration_sec) / 1000.0).round() as u64;

    Some(MediaProbe {
        duration_sec: (duration_sec * 100.0).round() / 100.0,
        size_bytes: file_size_bytes,
        bitrate_kbps,
        has_video,
        has_audio,
        video_codec,
        width,
        height,
        fps,
        pix_fmt: None,
        audio_codec,
        audio_channels,
        audio_sample_rate,
        audio_bitrate_kbps: 0,
        text_subtitle_indices,
        encoded_by_squash,
        fast_probe: true,
    })
}

fn check_udta_for_squash(udta: &[u8]) -> bool {
    for bx in iter_boxes(udta) {
        if &bx.fourcc == b"meta" && check_meta_for_squash(bx.payload) {
            return true;
        }
        if contains_ascii_ci(bx.payload, b"squash") {
            return true;
        }
    }
    false
}

fn check_meta_for_squash(meta: &[u8]) -> bool {
    // ISO meta FullBox has 4 bytes version/flags before child boxes; QuickTime meta may omit them.
    let slices: [&[u8]; 2] = [if meta.len() > 4 { &meta[4..] } else { &[] }, meta];
    for sl in slices {
        for bx in iter_boxes(sl) {
            if &bx.fourcc == b"ilst" && contains_ascii_ci(bx.payload, b"squash") {
                return true;
            }
        }
    }
    false
}

fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() || haystack.len() < needle_lower.len() {
        return false;
    }
    haystack
        .windows(needle_lower.len())
        .any(|w| w.iter().zip(needle_lower).all(|(a, b)| a.to_ascii_lowercase() == *b))
}

#[derive(Debug, Clone, Copy)]
pub struct EfficiencyMetrics {
    pub bloat_ratio: f64,
    pub est_savable_bytes: f64,
    pub quick_win_score: f64,
    pub codec_rank: u8,
}

/// Estimates how inefficiently compressed a probed video is relative to the active target config.
/// Higher `bloat_ratio` = worse bitrate waste per pixel / older codec; already-AV1 gets lowest score.
pub fn compute_efficiency_metrics(probe: &MediaProbe, config: &EncoderConfig) -> EfficiencyMetrics {
    let codec = probe
        .video_codec
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();

    // Codec priority rank (higher = older/less efficient, prioritized earlier)
    let (codec_penalty, codec_rank) = match codec.as_str() {
        "av1" => (if probe.encoded_by_squash { 0.02 } else { 0.12 }, 0u8),
        "hevc" | "h265" | "vp9" => (0.78, 1u8),
        "h264" | "avc" => (1.0, 2u8),
        "" => (0.5, 1u8),
        _ => (1.35, 3u8), // mpeg4, mpeg2, wmv, mjpeg, prores, vp8, flv1, etc.
    };

    if !probe.has_video || probe.duration_sec <= 0.1 || probe.bitrate_kbps == 0 {
        return EfficiencyMetrics {
            bloat_ratio: 0.0,
            est_savable_bytes: 0.0,
            quick_win_score: 0.0,
            codec_rank,
        };
    }

    if codec == "av1" && (probe.encoded_by_squash || probe.bitrate_kbps <= 1150) {
        return EfficiencyMetrics {
            bloat_ratio: 0.05,
            est_savable_bytes: 0.0,
            quick_win_score: 0.0,
            codec_rank: 0,
        };
    }

    let src_w = probe.width.max(320) as f64;
    let src_h = probe.height.max(240) as f64;
    let src_fps = if probe.fps > 1.0 {
        probe.fps.clamp(12.0, 120.0)
    } else {
        30.0
    };

    // Factor in target resolution & FPS caps from current preset/config
    let cap_h = config
        .max_resolution
        .parse::<u32>()
        .ok()
        .map(|h| h as f64);
    let (tgt_w, tgt_h) = match cap_h {
        Some(ch) if src_h > ch => {
            let scale = ch / src_h;
            ((src_w * scale).max(160.0), ch)
        }
        _ => (src_w, src_h),
    };
    let cap_fps = config.max_fps.parse::<u32>().ok().map(|f| f as f64);
    let tgt_fps = match cap_fps {
        Some(cf) if src_fps > cf + 0.5 => cf,
        _ => src_fps,
    };

    let tgt_pixels = (tgt_w * tgt_h).max(1.0);
    let res_factor = (tgt_pixels / 2_073_600.0).powf(0.72).clamp(0.15, 3.0);
    let fps_factor = (tgt_fps / 30.0).powf(0.45).clamp(0.65, 1.8);

    // Adjust reference bitrate subtly with CRF (46 is baseline; lower CRF -> higher target bitrate)
    let crf_factor = if config.video_codec == "libsvtav1" {
        2.0f64.powf((46.0 - (config.crf as f64)) / 10.0).clamp(0.45, 2.8)
    } else if config.video_codec == "libx265" {
        2.0f64.powf((28.0 - (config.crf as f64)) / 6.0).clamp(0.5, 2.8)
    } else {
        0.15
    };

    let audio_kbps = if probe.has_audio {
        if probe.audio_bitrate_kbps > 0 {
            probe.audio_bitrate_kbps.min(384) as f64
        } else {
            160.0
        }
    } else {
        0.0
    };

    let expected_out_kbps = (920.0 * res_factor * fps_factor * crf_factor + audio_kbps).max(140.0);
    let raw_ratio = (probe.bitrate_kbps as f64) / expected_out_kbps;
    let bloat_ratio = (raw_ratio * codec_penalty).clamp(0.05, 80.0);

    let est_savable_bytes = if bloat_ratio > 1.12 {
        let save_frac = (1.0 - (1.0 / bloat_ratio)).clamp(0.0, 0.94);
        (probe.size_bytes as f64) * save_frac
    } else {
        0.0
    };

    // Estimated relative encode work scales with duration * target pixel count * target fps
    let encode_work_units =
        (probe.duration_sec * (tgt_pixels / 2_073_600.0).powf(0.85) * (tgt_fps / 30.0)).max(1.0);
    let quick_win_score = est_savable_bytes / encode_work_units;

    EfficiencyMetrics {
        bloat_ratio,
        est_savable_bytes,
        quick_win_score,
        codec_rank,
    }
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ia = a.chars().peekable();
    let mut ib = b.chars().peekable();
    loop {
        match (ia.peek(), ib.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ca), Some(&cb)) => {
                if ca.is_ascii_digit() && cb.is_ascii_digit() {
                    let mut na = String::new();
                    while let Some(&c) = ia.peek() {
                        if c.is_ascii_digit() {
                            na.push(c);
                            ia.next();
                        } else {
                            break;
                        }
                    }
                    let mut nb = String::new();
                    while let Some(&c) = ib.peek() {
                        if c.is_ascii_digit() {
                            nb.push(c);
                            ib.next();
                        } else {
                            break;
                        }
                    }
                    let ta = na.trim_start_matches('0');
                    let tb = nb.trim_start_matches('0');
                    let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    let len_ord = na.len().cmp(&nb.len());
                    if len_ord != Ordering::Equal {
                        return len_ord;
                    }
                } else {
                    let la = ca.to_ascii_lowercase();
                    let lb = cb.to_ascii_lowercase();
                    if la != lb {
                        return la.cmp(&lb);
                    }
                    ia.next();
                    ib.next();
                }
            }
        }
    }
}

fn cmp_f64_desc(a: f64, b: f64) -> Ordering {
    b.partial_cmp(&a).unwrap_or(Ordering::Equal)
}

fn cmp_f64_asc(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

pub fn sort_items_by_mode(items: &mut Vec<QueueItem>, mode: QueueSortMode, config: &EncoderConfig) {
    let mut active = Vec::new();
    let mut queued = Vec::new();
    let mut finished = Vec::new();

    for it in items.drain(..) {
        match it.status {
            ItemStatus::Probing | ItemStatus::Encoding | ItemStatus::Verifying => active.push(it),
            ItemStatus::Queued => queued.push(it),
            _ => finished.push(it),
        }
    }

    // Finished items are NEVER reordered by queue sort — always newest-finished-first
    finished.sort_by(|a, b| {
        b.finished_seq
            .cmp(&a.finished_seq)
            .then_with(|| a.added_seq.cmp(&b.added_seq))
    });

    match mode {
        QueueSortMode::Default => {
            queued.sort_by_key(|it| it.added_seq);
        }
        QueueSortMode::MostInefficient => {
            queued.sort_by(|a, b| {
                let pa = a.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                let pb = b.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                match (pa, pb) {
                    (Some(ma), Some(mb)) => cmp_f64_desc(ma.bloat_ratio, mb.bloat_ratio)
                        .then_with(|| cmp_f64_desc(ma.est_savable_bytes, mb.est_savable_bytes))
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => b
                        .input_size_bytes
                        .cmp(&a.input_size_bytes)
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                }
            });
        }
        QueueSortMode::MostSavings => {
            queued.sort_by(|a, b| {
                let pa = a.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                let pb = b.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                match (pa, pb) {
                    (Some(ma), Some(mb)) => cmp_f64_desc(ma.est_savable_bytes, mb.est_savable_bytes)
                        .then_with(|| cmp_f64_desc(ma.bloat_ratio, mb.bloat_ratio))
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => b
                        .input_size_bytes
                        .cmp(&a.input_size_bytes)
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                }
            });
        }
        QueueSortMode::QuickWins => {
            queued.sort_by(|a, b| {
                let pa = a.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                let pb = b.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                match (pa, pb) {
                    (Some(ma), Some(mb)) => cmp_f64_desc(ma.quick_win_score, mb.quick_win_score)
                        .then_with(|| cmp_f64_desc(ma.est_savable_bytes, mb.est_savable_bytes))
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => b
                        .input_size_bytes
                        .cmp(&a.input_size_bytes)
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                }
            });
        }
        QueueSortMode::OldestCodecs => {
            queued.sort_by(|a, b| {
                let pa = a.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                let pb = b.probe.as_ref().map(|p| compute_efficiency_metrics(p, config));
                match (pa, pb) {
                    (Some(ma), Some(mb)) => mb
                        .codec_rank
                        .cmp(&ma.codec_rank)
                        .then_with(|| cmp_f64_desc(ma.bloat_ratio, mb.bloat_ratio))
                        .then_with(|| b.input_size_bytes.cmp(&a.input_size_bytes))
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => b
                        .input_size_bytes
                        .cmp(&a.input_size_bytes)
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                }
            });
        }
        QueueSortMode::LargestSize => {
            queued.sort_by(|a, b| {
                b.input_size_bytes
                    .cmp(&a.input_size_bytes)
                    .then_with(|| a.added_seq.cmp(&b.added_seq))
            });
        }
        QueueSortMode::SmallestSize => {
            queued.sort_by(|a, b| {
                a.input_size_bytes
                    .cmp(&b.input_size_bytes)
                    .then_with(|| a.added_seq.cmp(&b.added_seq))
            });
        }
        QueueSortMode::HighestBitrate => {
            queued.sort_by(|a, b| {
                let ba = a.probe.as_ref().map(|p| p.bitrate_kbps);
                let bb = b.probe.as_ref().map(|p| p.bitrate_kbps);
                match (ba, bb) {
                    (Some(x), Some(y)) => y
                        .cmp(&x)
                        .then_with(|| b.input_size_bytes.cmp(&a.input_size_bytes))
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => b
                        .input_size_bytes
                        .cmp(&a.input_size_bytes)
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                }
            });
        }
        QueueSortMode::LongestDuration => {
            queued.sort_by(|a, b| {
                let da = a.probe.as_ref().map(|p| p.duration_sec);
                let db = b.probe.as_ref().map(|p| p.duration_sec);
                match (da, db) {
                    (Some(x), Some(y)) => cmp_f64_desc(x, y)
                        .then_with(|| b.input_size_bytes.cmp(&a.input_size_bytes))
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => b
                        .input_size_bytes
                        .cmp(&a.input_size_bytes)
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                }
            });
        }
        QueueSortMode::ShortestDuration => {
            queued.sort_by(|a, b| {
                let da = a.probe.as_ref().map(|p| p.duration_sec);
                let db = b.probe.as_ref().map(|p| p.duration_sec);
                match (da, db) {
                    (Some(x), Some(y)) => cmp_f64_asc(x, y)
                        .then_with(|| a.input_size_bytes.cmp(&b.input_size_bytes))
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => a
                        .input_size_bytes
                        .cmp(&b.input_size_bytes)
                        .then_with(|| a.added_seq.cmp(&b.added_seq)),
                }
            });
        }
        QueueSortMode::NameAsc => {
            queued.sort_by(|a, b| {
                natural_cmp(&a.file_name, &b.file_name)
                    .then_with(|| a.added_seq.cmp(&b.added_seq))
            });
        }
    }

    items.extend(active);
    items.extend(queued);
    items.extend(finished);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::PresetId;

    fn make_box(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let len = (8 + payload.len()) as u32;
        let mut v = Vec::with_capacity(len as usize);
        v.extend_from_slice(&len.to_be_bytes());
        v.extend_from_slice(fourcc);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn parses_synthetic_mp4_moov_with_rotation_and_squash_tag() {
        // mvhd v0: timescale 1000, duration 60000 (60s)
        let mut mvhd = vec![0u8; 24];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&60000u32.to_be_bytes());

        // tkhd v0: 90-deg rotation matrix (a=0, b=1<<16, c=-(1<<16), d=0)
        let mut tkhd = vec![0u8; 84];
        tkhd[44..48].copy_from_slice(&(1i32 << 16).to_be_bytes());
        tkhd[52..56].copy_from_slice(&(-(1i32 << 16)).to_be_bytes());
        tkhd[76..80].copy_from_slice(&(1920u32 << 16).to_be_bytes());
        tkhd[80..84].copy_from_slice(&(1080u32 << 16).to_be_bytes());

        // mdhd v0: timescale 30000, duration 1800000 (60s)
        let mut mdhd = vec![0u8; 24];
        mdhd[12..16].copy_from_slice(&30000u32.to_be_bytes());
        mdhd[16..20].copy_from_slice(&1800000u32.to_be_bytes());

        let mut hdlr = vec![0u8; 16];
        hdlr[8..12].copy_from_slice(b"vide");

        // stsd -> avc1 entry with 1920x1080
        let mut avc1 = vec![0u8; 32];
        avc1[24..26].copy_from_slice(&1920u16.to_be_bytes());
        avc1[26..28].copy_from_slice(&1080u16.to_be_bytes());
        let mut stsd = vec![0u8; 8];
        stsd[4..8].copy_from_slice(&1u32.to_be_bytes());
        stsd.extend(make_box(b"avc1", &avc1));

        // stts: 1800 frames -> 30 fps over 60s
        let mut stts = vec![0u8; 16];
        stts[4..8].copy_from_slice(&1u32.to_be_bytes());
        stts[8..12].copy_from_slice(&1800u32.to_be_bytes());
        stts[12..16].copy_from_slice(&1000u32.to_be_bytes());

        let mut stbl = Vec::new();
        stbl.extend(make_box(b"stsd", &stsd));
        stbl.extend(make_box(b"stts", &stts));
        let minf = make_box(b"stbl", &stbl);
        let mut mdia = Vec::new();
        mdia.extend(make_box(b"mdhd", &mdhd));
        mdia.extend(make_box(b"hdlr", &hdlr));
        mdia.extend(make_box(b"minf", &minf));
        let mut trak = Vec::new();
        trak.extend(make_box(b"tkhd", &tkhd));
        trak.extend(make_box(b"mdia", &mdia));

        // udta -> meta -> ilst containing SquashBox
        let ilst = make_box(b"ilst", b"encoded_by=SquashBox");
        let mut meta = vec![0u8; 4];
        meta.extend(ilst);
        let udta = make_box(b"meta", &meta);

        let mut moov = Vec::new();
        moov.extend(make_box(b"mvhd", &mvhd));
        moov.extend(make_box(b"trak", &trak));
        moov.extend(make_box(b"udta", &udta));

        let probe = parse_moov_bytes(&moov, 30_000_000).expect("moov should parse");
        assert!(probe.fast_probe);
        assert!(probe.has_video);
        assert_eq!(probe.video_codec.as_deref(), Some("h264"));
        // 90° rotated 1920x1080 -> 1080x1920
        assert_eq!(probe.width, 1080);
        assert_eq!(probe.height, 1920);
        assert!((probe.fps - 30.0).abs() < 0.01);
        assert!((probe.duration_sec - 60.0).abs() < 0.01);
        assert_eq!(probe.bitrate_kbps, 4000);
        assert!(probe.encoded_by_squash);
    }

    #[test]
    fn bloated_h264_ranks_above_compact_av1() {
        let cfg = EncoderConfig::for_preset(&PresetId::Av1Essential);
        let bloated = MediaProbe {
            duration_sec: 600.0,
            size_bytes: 900_000_000,
            bitrate_kbps: 12_000,
            has_video: true,
            has_audio: true,
            video_codec: Some("h264".into()),
            width: 1920,
            height: 1080,
            fps: 60.0,
            ..Default::default()
        };
        let compact_av1 = MediaProbe {
            duration_sec: 600.0,
            size_bytes: 70_000_000,
            bitrate_kbps: 933,
            has_video: true,
            has_audio: true,
            video_codec: Some("av1".into()),
            width: 1920,
            height: 1080,
            fps: 30.0,
            encoded_by_squash: true,
            ..Default::default()
        };
        let m_bloat = compute_efficiency_metrics(&bloated, &cfg);
        let m_av1 = compute_efficiency_metrics(&compact_av1, &cfg);
        assert!(m_bloat.bloat_ratio > 8.0);
        assert!(m_bloat.est_savable_bytes > 700_000_000.0);
        assert!(m_av1.bloat_ratio < 0.2);
        assert_eq!(m_av1.est_savable_bytes, 0.0);
    }

    #[test]
    fn natural_sort_handles_numbers_cleanly() {
        assert_eq!(natural_cmp("ep2.mp4", "ep10.mp4"), Ordering::Less);
        assert_eq!(natural_cmp("Video 10.mp4", "video 2.mp4"), Ordering::Greater);
        assert_eq!(natural_cmp("same.mp4", "SAME.mp4"), Ordering::Equal);
    }

    #[test]
    fn sort_never_reorders_finished_items_and_keeps_newest_first() {
        let cfg = EncoderConfig::for_preset(&PresetId::Av1Essential);
        let mk = |id: &str, name: &str, status: ItemStatus, size: u64, added: u64, fin: u64| QueueItem {
            id: id.into(),
            input_path: format!("C:\\v\\{name}"),
            file_name: name.into(),
            relative_dir: String::new(),
            input_size_bytes: size,
            probe: None,
            status,
            output_path: None,
            output_size_bytes: None,
            saved_bytes: None,
            saved_pct: None,
            elapsed_sec: None,
            verified: false,
            original_deleted: false,
            force_encode: false,
            added_seq: added,
            finished_seq: fin,
            mtime_ms: 0,
            note: None,
            error: None,
        };

        let mut items = vec![
            mk("done_old", "zzz_huge.mp4", ItemStatus::Done, 9_000_000_000, 1, 1),
            mk("q_small", "small.mp4", ItemStatus::Queued, 100_000_000, 2, 0),
            mk("act", "active.mp4", ItemStatus::Encoding, 500_000_000, 3, 0),
            mk("done_new", "aaa_tiny.mp4", ItemStatus::Done, 50_000_000, 4, 2),
            mk("q_big", "big.mp4", ItemStatus::Queued, 2_000_000_000, 5, 0),
        ];

        sort_items_by_mode(&mut items, QueueSortMode::LargestSize, &cfg);
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["act", "q_big", "q_small", "done_new", "done_old"]);

        sort_items_by_mode(&mut items, QueueSortMode::Default, &cfg);
        let ids_def: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids_def, vec!["act", "q_small", "q_big", "done_new", "done_old"]);
    }
}
