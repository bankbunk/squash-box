use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::models::{CpuPriority, EncoderConfig, MediaProbe};
use crate::win_native::configure_hidden_command;

const TEXT_SUB_CODECS: &[&str] = &[
    "subrip", "srt", "ass", "ssa", "webvtt", "mov_text", "text", "ttml", "jacosub", "microdvd",
];

const LOSSLESS_AUDIO_CODECS: &[&str] = &[
    "flac", "alac", "wavpack", "ape", "tta", "truehd", "mlp",
];

fn parse_fps(raw: Option<&str>) -> f64 {
    let s = match raw {
        Some(v) if !v.is_empty() && v != "0/0" && v != "N/A" => v,
        _ => return 0.0,
    };
    if let Some((a, b)) = s.split_once('/') {
        let num = a.parse::<f64>().unwrap_or(0.0);
        let den = b.parse::<f64>().unwrap_or(0.0);
        if den > 0.0 {
            return (num / den * 1000.0).round() / 1000.0;
        }
        return 0.0;
    }
    (s.parse::<f64>().unwrap_or(0.0) * 1000.0).round() / 1000.0
}

fn is_lossless_audio(codec: &str) -> bool {
    let low = codec.to_ascii_lowercase();
    LOSSLESS_AUDIO_CODECS.contains(&low.as_str()) || low.starts_with("pcm_")
}

fn container_supports_audio(container: &str, codec: &str) -> bool {
    let c = codec.to_ascii_lowercase();
    match container {
        "mp4" => matches!(c.as_str(), "aac" | "mp3" | "opus"),
        "m4a" => matches!(c.as_str(), "aac" | "alac"),
        "mkv" => matches!(
            c.as_str(),
            "aac"
                | "opus"
                | "vorbis"
                | "flac"
                | "mp3"
                | "ac3"
                | "eac3"
                | "dts"
                | "alac"
                | "pcm_s16le"
                | "pcm_s24le"
                | "pcm_s32le"
                | "pcm_f32le"
                | "pcm_s16be"
                | "pcm_s24be"
                | "truehd"
                | "mlp"
        ),
        _ => false,
    }
}

pub fn resolve_container(config: &EncoderConfig) -> String {
    let cont = config.container.to_ascii_lowercase();
    if config.video_codec == "none" {
        return match cont.as_str() {
            "m4a" | "opus" | "flac" => cont,
            _ => match config.audio_codec.as_str() {
                "libopus" => "opus".into(),
                _ => "m4a".into(),
            },
        };
    }
    if matches!(cont.as_str(), "mp4" | "mkv") {
        cont
    } else {
        "mp4".into()
    }
}

fn match_source_audio_bitrate(probe: &MediaProbe, target_enc: &str) -> u16 {
    let src_codec = probe.audio_codec.as_deref().unwrap_or("");
    let src_br = probe.audio_bitrate_kbps;
    let channels = probe.audio_channels.max(1) as u32;
    let lossless = is_lossless_audio(src_codec);

    if target_enc == "libopus" {
        let max_br = (256 * channels).min(510);
        if src_br > 0 {
            return src_br.clamp(32, max_br) as u16;
        }
        return (if lossless { 256 } else if channels <= 2 { 192 } else { 320 }).min(max_br) as u16;
    }

    let max_br = if channels <= 2 {
        320
    } else {
        (128 * channels).min(640)
    };
    if src_br > 0 {
        return src_br.clamp(64, max_br) as u16;
    }
    if lossless {
        return max_br as u16;
    }
    (if channels <= 2 { 256 } else { 384 }).min(max_br) as u16
}

#[derive(Debug, Clone)]
pub struct AudioPlan {
    pub encoder: String, // "copy" | "aac" | "libopus" | "none"
    pub bitrate_kbps: u16,
    pub note: Option<String>,
}

pub fn resolve_audio_plan(
    probe: &MediaProbe,
    config: &EncoderConfig,
    container: &str,
) -> AudioPlan {
    if config.audio_codec == "none" || !probe.has_audio {
        return AudioPlan {
            encoder: "none".into(),
            bitrate_kbps: 0,
            note: None,
        };
    }

    let src_codec = probe
        .audio_codec
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let src_br = probe.audio_bitrate_kbps;

    if config.audio_codec == "copy" {
        if src_codec.is_empty() || container_supports_audio(container, &src_codec) {
            return AudioPlan {
                encoder: "copy".into(),
                bitrate_kbps: if src_br > 0 { src_br as u16 } else { 192 },
                note: None,
            };
        }
        let fallback_enc = if container == "opus" { "libopus" } else { "aac" };
        let matched = match_source_audio_bitrate(probe, fallback_enc);
        return AudioPlan {
            encoder: fallback_enc.into(),
            bitrate_kbps: matched,
            note: Some(format!(
                "Audio {src_codec} converted to {} {matched}k for .{container}",
                fallback_enc.replace("lib", "").to_uppercase()
            )),
        };
    }

    // Explicit AAC / Opus: smart-copy if already compatible and <= target bitrate
    let target_br = config.audio_bitrate_kbps.clamp(64, 320);
    if !src_codec.is_empty()
        && container_supports_audio(container, &src_codec)
        && src_br > 0
        && (src_br as f64) <= (target_br as f64) * 1.15
    {
        return AudioPlan {
            encoder: "copy".into(),
            bitrate_kbps: src_br as u16,
            note: None,
        };
    }

    AudioPlan {
        encoder: if config.audio_codec == "libopus" {
            "libopus".into()
        } else {
            "aac".into()
        },
        bitrate_kbps: target_br,
        note: None,
    }
}

pub fn probe_media(ffprobe_bin: &Path, file_path: &Path) -> Result<MediaProbe, String> {
    probe_media_inner(ffprobe_bin, file_path, false)
}

/// Faster `ffprobe` invocation for background queue scanning of non-MP4 files.
/// Limits probe window (`analyzeduration`/`probesize`) so MKV/TS/WebM inspect ~3× faster.
pub fn probe_media_quick(ffprobe_bin: &Path, file_path: &Path) -> Result<MediaProbe, String> {
    probe_media_inner(ffprobe_bin, file_path, true)
}

fn probe_media_inner(ffprobe_bin: &Path, file_path: &Path, quick: bool) -> Result<MediaProbe, String> {
    let mut cmd = Command::new(ffprobe_bin);
    cmd.args(["-v", "quiet"]);
    if quick {
        cmd.args(["-analyzeduration", "150000", "-probesize", "524288"]);
    }
    cmd.args([
        "-print_format",
        "json",
        "-show_format",
        "-show_streams",
    ]);
    cmd.arg(file_path);
    configure_hidden_command(&mut cmd, None);

    let out = cmd
        .output()
        .map_err(|e| format!("Failed launching ffprobe: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("ffprobe could not read this media file (corrupt or unsupported).".into());
    }

    let root: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("Invalid ffprobe JSON: {e}"))?;
    let fmt = root.get("format").unwrap_or(&Value::Null);
    let streams = root
        .get("streams")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let v_stream = streams.iter().find(|s| {
        s.get("codec_type").and_then(|v| v.as_str()) == Some("video")
            && s.get("disposition")
                .and_then(|d| d.get("attached_pic"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                != 1
    });
    let a_stream = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("audio"));
    let sub_streams: Vec<&Value> = streams
        .iter()
        .filter(|s| s.get("codec_type").and_then(|v| v.as_str()) == Some("subtitle"))
        .collect();

    let duration_sec = parse_f64_field(fmt.get("duration"))
        .or_else(|| v_stream.and_then(|s| parse_f64_field(s.get("duration"))))
        .or_else(|| a_stream.and_then(|s| parse_f64_field(s.get("duration"))))
        .unwrap_or(0.0);

    let size_bytes = std::fs::metadata(file_path).map(|m| m.len()).unwrap_or(0);
    let bitrate_kbps = parse_f64_field(fmt.get("bit_rate"))
        .map(|b| (b / 1000.0).round() as u64)
        .unwrap_or_else(|| {
            if duration_sec > 0.0 {
                ((size_bytes as f64 * 8.0 / duration_sec) / 1000.0).round() as u64
            } else {
                0
            }
        });

    let mut text_subtitle_indices = Vec::new();
    for (idx, s) in sub_streams.iter().enumerate() {
        let cname = s
            .get("codec_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if TEXT_SUB_CODECS.contains(&cname.as_str()) {
            text_subtitle_indices.push(idx);
        }
    }

    let mut encoded_by_squash = false;
    if let Some(tags) = fmt.get("tags").and_then(|t| t.as_object()) {
        for (k, v) in tags {
            let kl = k.to_ascii_lowercase();
            let vl = v.as_str().unwrap_or("").to_ascii_lowercase();
            if (kl.contains("encod") || kl == "comment") && vl.contains("squash") {
                encoded_by_squash = true;
            }
        }
    }

    let mut probe = MediaProbe {
        duration_sec: (duration_sec * 100.0).round() / 100.0,
        size_bytes,
        bitrate_kbps,
        has_video: v_stream.is_some(),
        has_audio: a_stream.is_some(),
        text_subtitle_indices,
        encoded_by_squash,
        fast_probe: quick,
        ..Default::default()
    };

    if let Some(vs) = v_stream {
        let fps = parse_fps(vs.get("avg_frame_rate").and_then(|v| v.as_str()));
        let fps = if fps > 0.0 {
            fps
        } else {
            parse_fps(vs.get("r_frame_rate").and_then(|v| v.as_str()))
        };
        probe.video_codec = vs
            .get("codec_name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        probe.width = vs.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        probe.height = vs.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        probe.fps = fps;
        probe.pix_fmt = vs
            .get("pix_fmt")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
    }

    if let Some(as_) = a_stream {
        probe.audio_codec = as_
            .get("codec_name")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        probe.audio_channels = as_.get("channels").and_then(|v| v.as_u64()).unwrap_or(2) as u16;
        probe.audio_sample_rate = parse_f64_field(as_.get("sample_rate"))
            .unwrap_or(48000.0) as u32;
        let abr = parse_f64_field(as_.get("bit_rate")).or_else(|| {
            as_.get("tags")
                .and_then(|t| t.as_object())
                .and_then(|map| {
                    map.iter()
                        .find(|(k, _)| {
                            let ku = k.to_ascii_uppercase();
                            ku == "BPS" || ku.starts_with("BPS-")
                        })
                        .and_then(|(_, v)| parse_f64_field(Some(v)))
                })
        });
        probe.audio_bitrate_kbps = abr.map(|b| (b / 1000.0).round() as u32).unwrap_or(0);
    }

    Ok(probe)
}

fn parse_f64_field(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    v.as_str()?.parse::<f64>().ok()
}

pub fn should_skip_already_av1(probe: &MediaProbe, config: &EncoderConfig) -> Option<String> {
    if config.video_codec != "libsvtav1" {
        return None;
    }
    let is_av1 = probe
        .video_codec
        .as_deref()
        .map(|c| c.eq_ignore_ascii_case("av1"))
        .unwrap_or(false);
    if !is_av1 {
        return None;
    }
    if probe.encoded_by_squash {
        return Some("Already compressed by Squash Box (AV1)".into());
    }
    // Check if resolution fits cap and bitrate is already low-bitrate AV1
    let max_h = config.max_resolution.parse::<u32>().ok();
    let res_ok = max_h.map(|cap| probe.height <= cap).unwrap_or(true);
    if res_ok && probe.bitrate_kbps > 0 && probe.bitrate_kbps <= 1150 {
        return Some(format!(
            "Already compact AV1 ({} kbps) — skipped",
            probe.bitrate_kbps
        ));
    }
    None
}

pub fn build_video_filters(probe: &MediaProbe, config: &EncoderConfig) -> (Vec<String>, bool) {
    let mut vf = Vec::new();
    if config.deinterlace {
        vf.push("bwdif=mode=send_frame:parity=auto:deint=all".to_string());
    }

    if let Ok(cap_h) = config.max_resolution.parse::<u32>() {
        if probe.height > cap_h {
            vf.push(format!("scale=-2:{cap_h}:flags=lanczos"));
        } else if (probe.width % 2 == 1) || (probe.height % 2 == 1) {
            vf.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
        }
    } else if (probe.width % 2 == 1) || (probe.height % 2 == 1) {
        vf.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
    }

    match config.denoise.as_str() {
        "light" => vf.push("hqdn3d=1.5:1.5:4:4".to_string()),
        "medium" => vf.push("hqdn3d=3.0:2.5:6:5".to_string()),
        _ => {}
    }

    let mut force_cfr = false;
    if let Ok(target_fps) = config.max_fps.parse::<u32>() {
        if config.fps_mode.eq_ignore_ascii_case("cfr") {
            vf.push(format!("fps={target_fps}"));
            force_cfr = true;
        } else if probe.fps <= 0.0 || probe.fps > (target_fps as f64) + 0.5 {
            // Peak mode: only cap higher FPS; never duplicate frames on 24/25fps sources
            vf.push(format!("fps={target_fps}"));
        }
    }

    (vf, force_cfr)
}

pub fn compute_svt_lp(logical_cores: usize, concurrency: usize, priority: &CpuPriority) -> Option<usize> {
    if concurrency >= 2 {
        return Some((logical_cores / concurrency).max(4));
    }
    if *priority == CpuPriority::Eco {
        return Some((logical_cores / 2).max(2));
    }
    None
}

pub fn build_ffmpeg_args(
    input_path: &Path,
    output_path: &Path,
    probe: &MediaProbe,
    config: &EncoderConfig,
    container: &str,
    svt_lp: Option<usize>,
) -> (Vec<String>, Option<String>) {
    let audio_plan = resolve_audio_plan(probe, config, container);
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostats".into(),
        "-loglevel".into(),
        "warning".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-i".into(),
        input_path.to_string_lossy().to_string(),
    ];

    // Stream mapping
    if config.video_codec == "none" {
        args.extend(["-vn".into()]);
    } else if probe.has_video {
        args.extend(["-map".into(), "0:v:0".into()]);
    }

    if audio_plan.encoder == "none" {
        args.push("-an".into());
    } else if probe.has_audio {
        args.extend(["-map".into(), "0:a:0?".into()]);
    }

    // Subtitles
    if config.keep_subtitles && config.video_codec != "none" && !probe.text_subtitle_indices.is_empty() {
        if container == "mp4" {
            for &s_idx in &probe.text_subtitle_indices {
                args.extend(["-map".into(), format!("0:s:{s_idx}?")]);
            }
            args.extend(["-c:s".into(), "mov_text".into()]);
        } else if container == "mkv" {
            args.extend(["-map".into(), "0:s?".into(), "-c:s".into(), "copy".into()]);
        }
    } else {
        args.push("-sn".into());
    }

    // Metadata & chapters
    if config.keep_metadata {
        args.extend(["-map_metadata".into(), "0".into()]);
    } else {
        args.extend(["-map_metadata".into(), "-1".into()]);
    }
    args.extend(["-metadata".into(), "encoded_by=SquashBox".into()]);

    if config.keep_chapters {
        args.extend(["-map_chapters".into(), "0".into()]);
    } else {
        args.extend(["-map_chapters".into(), "-1".into()]);
    }

    // Video filters & codec
    if config.video_codec != "none" && probe.has_video {
        let (vf, force_cfr) = build_video_filters(probe, config);
        if !vf.is_empty() {
            args.extend(["-vf".into(), vf.join(",")]);
        }
        if force_cfr {
            args.extend(["-fps_mode".into(), "cfr".into()]);
        } else {
            args.extend(["-fps_mode".into(), "passthrough".into()]);
        }

        match config.video_codec.as_str() {
            "libsvtav1" => {
                let pix = if config.bit_depth == 10 {
                    "yuv420p10le"
                } else {
                    "yuv420p"
                };
                let preset = if config.encoder_preset.chars().all(|c| c.is_ascii_digit())
                    && !config.encoder_preset.is_empty()
                {
                    config.encoder_preset.clone()
                } else {
                    "6".into()
                };
                let mut svt_params = vec!["tune=0".to_string(), "enable-overlays=1".to_string()];
                if config.av1_film_grain >= 1 && config.av1_film_grain <= 50 {
                    svt_params.push(format!("film-grain={}", config.av1_film_grain));
                    svt_params.push("film-grain-denoise=1".to_string());
                }
                if let Some(lp) = svt_lp {
                    svt_params.push(format!("lp={lp}"));
                }
                args.extend([
                    "-c:v".into(),
                    "libsvtav1".into(),
                    "-pix_fmt".into(),
                    pix.into(),
                    "-preset".into(),
                    preset,
                    "-crf".into(),
                    config.crf.clamp(1, 63).to_string(),
                    "-svtav1-params".into(),
                    svt_params.join(":"),
                ]);
            }
            "libx265" => {
                let pix = if config.bit_depth == 10 {
                    "yuv420p10le"
                } else {
                    "yuv420p"
                };
                let preset = if config.encoder_preset.is_empty() {
                    "medium".into()
                } else {
                    config.encoder_preset.clone()
                };
                args.extend([
                    "-c:v".into(),
                    "libx265".into(),
                    "-pix_fmt".into(),
                    pix.into(),
                    "-preset".into(),
                    preset,
                    "-crf".into(),
                    config.crf.clamp(1, 51).to_string(),
                    "-x265-params".into(),
                    "log-level=error:aq-mode=3:strong-intra-smoothing=0".into(),
                ]);
                if container == "mp4" {
                    args.extend(["-tag:v".into(), "hvc1".into()]);
                }
            }
            _ => {
                args.extend(["-c:v".into(), "copy".into()]);
            }
        }
    }

    // Audio codec
    if audio_plan.encoder == "copy" {
        args.extend(["-c:a".into(), "copy".into()]);
    } else if audio_plan.encoder != "none" {
        args.extend([
            "-c:a".into(),
            audio_plan.encoder.clone(),
            "-b:a".into(),
            format!("{}k", audio_plan.bitrate_kbps),
        ]);
    }

    // Container optimization
    if config.faststart && matches!(container, "mp4" | "m4a") {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }

    args.push(output_path.to_string_lossy().to_string());
    (args, audio_plan.note)
}

/// 6-point playability & integrity verification before replacing or deleting an original file.
pub fn verify_encoded_file(
    ffmpeg_bin: &Path,
    ffprobe_bin: &Path,
    src_probe: &MediaProbe,
    out_path: &Path,
    config: &EncoderConfig,
) -> Result<MediaProbe, String> {
    let out_size = std::fs::metadata(out_path)
        .map_err(|e| format!("Verification failed: output missing ({e})"))?
        .len();
    if out_size < 4096 {
        return Err("Verification failed: output file is unexpectedly tiny or empty.".into());
    }

    let out_probe = probe_media(ffprobe_bin, out_path)
        .map_err(|e| format!("Verification failed: ffprobe rejected output ({e})"))?;

    if config.video_codec != "none" && src_probe.has_video {
        if !out_probe.has_video || out_probe.width == 0 || out_probe.height == 0 {
            return Err("Verification failed: output video stream is missing or invalid.".into());
        }
    }

    if config.audio_codec != "none" && src_probe.has_audio && !out_probe.has_audio {
        return Err("Verification failed: expected audio stream is missing in output.".into());
    }

    // Duration parity check
    if src_probe.duration_sec > 2.0 {
        let tolerance = (src_probe.duration_sec * 0.025).max(2.5);
        let diff = (src_probe.duration_sec - out_probe.duration_sec).abs();
        if diff > tolerance {
            return Err(format!(
                "Verification failed: duration mismatch (src {:.1}s vs out {:.1}s).",
                src_probe.duration_sec, out_probe.duration_sec
            ));
        }
    }

    // 3-point real frame decode test (start, middle, near-end) to prove real playability
    if config.video_codec != "none" && out_probe.has_video {
        let dur = out_probe.duration_sec.max(src_probe.duration_sec);
        let mut points: Vec<f64> = vec![0.0];
        if dur > 12.0 {
            points.push((dur * 0.5).floor());
        }
        if dur > 6.0 {
            points.push((dur - 3.0).max(0.5).floor());
        }
        for ts in points {
            let mut cmd = Command::new(ffmpeg_bin);
            cmd.args([
                "-v",
                "error",
                "-ss",
                &format!("{ts:.2}"),
                "-i",
                &out_path.to_string_lossy(),
                "-frames:v",
                "8",
                "-f",
                "null",
                "-",
            ]);
            configure_hidden_command(&mut cmd, None);
            let res = cmd
                .output()
                .map_err(|e| format!("Verification decode check failed to start: {e}"))?;
            let stderr = String::from_utf8_lossy(&res.stderr).trim().to_string();
            if !res.status.success() || !stderr.is_empty() {
                return Err(format!(
                    "Verification decode check failed at {ts:.0}s: {}",
                    if stderr.is_empty() {
                        "non-zero exit".into()
                    } else {
                        stderr.lines().next().unwrap_or("decode error").to_string()
                    }
                ));
            }
        }
    }

    Ok(out_probe)
}

pub fn describe_source(probe: &MediaProbe) -> String {
    let mut parts = Vec::new();
    if let Some(vc) = &probe.video_codec {
        parts.push(vc.to_uppercase());
    }
    if probe.height > 0 {
        parts.push(format!("{}p", probe.height));
    }
    if probe.fps > 0.0 {
        parts.push(format!("{:.0}fps", probe.fps.round()));
    }
    if parts.is_empty() {
        "Media".into()
    } else {
        parts.join(" ")
    }
}

pub fn describe_target(config: &EncoderConfig) -> String {
    match config.video_codec.as_str() {
        "libsvtav1" => format!("AV1 10-bit · CRF {} · P{}", config.crf, config.encoder_preset),
        "libx265" => format!("HEVC 10-bit · CRF {} · {}", config.crf, config.encoder_preset),
        "none" => format!("Audio Only · .{}", resolve_container(config)),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::PresetId;

    fn sample_probe() -> MediaProbe {
        MediaProbe {
            duration_sec: 1200.0,
            size_bytes: 2_000_000_000,
            bitrate_kbps: 13_333,
            has_video: true,
            has_audio: true,
            video_codec: Some("h264".into()),
            width: 1920,
            height: 1080,
            fps: 60.0,
            pix_fmt: Some("yuv420p".into()),
            audio_codec: Some("aac".into()),
            audio_channels: 2,
            audio_sample_rate: 48000,
            audio_bitrate_kbps: 192,
            text_subtitle_indices: vec![],
            encoded_by_squash: false,
            fast_probe: false,
        }
    }

    #[test]
    fn av1_essential_args_match_squash_web() {
        let cfg = EncoderConfig::for_preset(&PresetId::Av1Essential);
        let probe = sample_probe();
        let (args, note) = build_ffmpeg_args(
            Path::new("in.mp4"),
            Path::new("out.mp4"),
            &probe,
            &cfg,
            "mp4",
            Some(10),
        );
        assert!(note.is_none());
        let joined = args.join(" ");
        assert!(joined.contains("-c:v libsvtav1"));
        assert!(joined.contains("-pix_fmt yuv420p10le"));
        assert!(joined.contains("-preset 6"));
        assert!(joined.contains("-crf 46"));
        assert!(joined.contains("-svtav1-params tune=0:enable-overlays=1:lp=10"));
        assert!(joined.contains("-c:a copy"));
        assert!(joined.contains("-movflags +faststart"));
        assert!(joined.contains("-vf fps=30"));
    }

    #[test]
    fn peak_fps_preserves_24fps_sources() {
        let cfg = EncoderConfig::for_preset(&PresetId::Av1Essential);
        let mut probe = sample_probe();
        probe.fps = 23.976;
        let (vf, cfr) = build_video_filters(&probe, &cfg);
        assert!(!cfr);
        assert!(!vf.iter().any(|f| f.starts_with("fps=")));
    }

    #[test]
    fn incompatible_mp4_audio_converts_cleanly() {
        let cfg = EncoderConfig::for_preset(&PresetId::Av1Essential);
        let mut probe = sample_probe();
        probe.audio_codec = Some("ac3".into());
        probe.audio_bitrate_kbps = 384;
        let plan = resolve_audio_plan(&probe, &cfg, "mp4");
        assert_eq!(plan.encoder, "aac");
        assert_eq!(plan.bitrate_kbps, 320);
        assert!(plan.note.is_some());
    }

    #[test]
    fn svt_lp_pinning_scales_with_workers() {
        assert_eq!(compute_svt_lp(12, 1, &CpuPriority::Background), None);
        assert_eq!(compute_svt_lp(12, 1, &CpuPriority::Eco), Some(6));
        assert_eq!(compute_svt_lp(20, 2, &CpuPriority::Background), Some(10));
    }
}
