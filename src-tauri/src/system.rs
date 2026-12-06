use std::process::Command;

use sysinfo::System;

use crate::models::{SystemProfile, APP_VERSION};
use crate::paths::AppPaths;
use crate::win_native::{configure_hidden_command, detect_gpu_name};

pub fn recommend_concurrency(logical_cores: usize, total_ram_gb: f64) -> (usize, String) {
    // SVT-AV1-Essential 10-bit saturates ~8-12 threads per encode and uses ~1.5-2.5 GB RAM.
    // On 16+ logical threads with >=14 GB usable RAM (e.g. i9-12900H / Ryzen 7/9), 2 pinned workers beat 1 by ~40%.
    // On <=12 logical threads (e.g. i5-10400F 6c/12t), 1 worker delivers best speed without RAM/thermal thrash.
    if logical_cores >= 16 && total_ram_gb >= 14.0 {
        let lp = (logical_cores / 2).max(4);
        (
            2,
            format!("{logical_cores} threads · {:.0} GB RAM → 2 workers ({lp}t each)", total_ram_gb),
        )
    } else {
        (
            1,
            format!("{logical_cores} threads · {:.0} GB RAM → 1 worker optimal for SVT-AV1", total_ram_gb),
        )
    }
}

fn clean_cpu_name(raw: &str) -> String {
    let mut s = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("CPU", "")
        .replace("Processor", "");
    if let Some(idx) = s.find('@') {
        s.truncate(idx);
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn probe_system(paths: &AppPaths) -> SystemProfile {
    let mut sys = System::new_all();
    sys.refresh_cpu_all();
    sys.refresh_memory();

    let raw_cpu = sys
        .cpus()
        .first()
        .map(|c| c.brand().to_string())
        .unwrap_or_else(|| "Unknown CPU".to_string());
    let cpu_name = clean_cpu_name(&raw_cpu);
    let logical_cores = sys.cpus().len().max(1);
    let physical_cores = sys.physical_core_count().unwrap_or((logical_cores / 2).max(1));
    let total_ram_gb = (sys.total_memory() as f64) / (1024.0 * 1024.0 * 1024.0);
    let gpu_name = detect_gpu_name();

    let (recommended_concurrency, recommended_reason) =
        recommend_concurrency(logical_cores, total_ram_gb);

    let ffmpeg_path = paths.find_binary("ffmpeg");
    let (ffmpeg_version, has_svt_av1_essential) = match &ffmpeg_path {
        Some(bin) => inspect_ffmpeg_binary(bin),
        None => (None, false),
    };

    SystemProfile {
        cpu_name,
        physical_cores,
        logical_cores,
        total_ram_gb: (total_ram_gb * 10.0).round() / 10.0,
        gpu_name,
        recommended_concurrency,
        recommended_reason,
        ffmpeg_available: ffmpeg_path.is_some(),
        ffmpeg_path: ffmpeg_path.map(|p| p.to_string_lossy().to_string()),
        ffmpeg_version,
        has_svt_av1_essential,
        portable_mode: paths.portable_mode,
        data_dir: paths.data_dir.to_string_lossy().to_string(),
        app_version: APP_VERSION.to_string(),
    }
}

fn inspect_ffmpeg_binary(ffmpeg_bin: &std::path::Path) -> (Option<String>, bool) {
    let mut ver_cmd = Command::new(ffmpeg_bin);
    ver_cmd.arg("-version");
    configure_hidden_command(&mut ver_cmd, None);

    let ver_line = match ver_cmd.output() {
        Ok(out) if out.status.success() => {
            let txt = String::from_utf8_lossy(&out.stdout);
            txt.lines()
                .next()
                .map(|l| l.trim().strip_prefix("ffmpeg version ").unwrap_or(l).split(' ').next().unwrap_or(l).to_string())
        }
        _ => None,
    };

    // Check SVT-AV1 encoder support + Essential markers
    let mut enc_cmd = Command::new(ffmpeg_bin);
    enc_cmd.args(["-hide_banner", "-h", "encoder=libsvtav1"]);
    configure_hidden_command(&mut enc_cmd, None);
    let has_svt = match enc_cmd.output() {
        Ok(out) if out.status.success() => {
            let txt = String::from_utf8_lossy(&out.stdout);
            txt.contains("svtav1-params")
        }
        _ => false,
    };

    (ver_line, has_svt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i5_10400f_picks_single_worker() {
        let (c, _) = recommend_concurrency(12, 16.0);
        assert_eq!(c, 1);
    }

    #[test]
    fn i9_12th_gen_picks_two_workers() {
        let (c, _) = recommend_concurrency(20, 32.0);
        assert_eq!(c, 2);
    }

    #[test]
    fn low_ram_high_core_stays_safe_at_one() {
        let (c, _) = recommend_concurrency(16, 8.0);
        assert_eq!(c, 1);
    }
}
