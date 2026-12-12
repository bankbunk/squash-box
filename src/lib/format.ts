import type { EncoderConfig, MediaProbe } from '../types';

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes)) return '—';
  const sign = bytes < 0 ? '-' : '';
  const abs = Math.abs(bytes);
  if (abs < 1024) return `${sign}${abs} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let val = abs / 1024;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  const digits = val >= 100 ? 0 : val >= 10 ? 1 : 2;
  return `${sign}${val.toFixed(digits)} ${units[idx]}`;
}

export function formatDuration(sec: number | null | undefined): string {
  if (sec == null || !Number.isFinite(sec) || sec < 0) return '—';
  const total = Math.floor(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  }
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

export function formatEta(sec: number | null | undefined): string {
  if (sec == null || !Number.isFinite(sec) || sec <= 0) return '—';
  const total = Math.ceil(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${String(s).padStart(2, '0')}s`;
  return `${s}s`;
}

export function describePipeline(
  videoCodec: string,
  crf: number,
  preset: string,
  maxRes: string,
  maxFps: string,
  fpsMode: string,
  audioCodec: string,
  container: string,
): string {
  if (videoCodec === 'none') {
    return `Audio Only · ${audioCodec === 'copy' ? 'Untouched copy' : audioCodec.toUpperCase()} · .${container}`;
  }
  const enc =
    videoCodec === 'libsvtav1'
      ? `SVT-AV1-Essential 10-bit · CRF ${crf} · P${preset}`
      : `x265 10-bit · CRF ${crf} · ${preset}`;
  const res = maxRes === 'source' ? 'Original res' : `≤${maxRes}p`;
  const fps = maxFps === 'source' ? 'Original fps' : `${fpsMode === 'peak' ? 'Peak ' : ''}${maxFps}fps`;
  const aud = audioCodec === 'copy' ? 'Audio copy' : audioCodec === 'none' ? 'No audio' : audioCodec.toUpperCase();
  return `${enc} · ${res} ${fps} · ${aud}`;
}

export function describeConfigShort(cfg: EncoderConfig): string {
  if (cfg.videoCodec === 'none') {
    return `Audio · ${cfg.audioCodec === 'copy' ? 'Copy' : cfg.audioCodec.toUpperCase()} · .${cfg.container}`;
  }
  const codec = cfg.videoCodec === 'libsvtav1' ? 'AV1' : 'HEVC';
  const preset = cfg.videoCodec === 'libsvtav1' ? `P${cfg.encoderPreset}` : cfg.encoderPreset;
  const res = cfg.maxResolution === 'source' ? 'Orig' : `≤${cfg.maxResolution}p`;
  return `${codec} · CRF ${cfg.crf} · ${preset} · ${res}`;
}

export function configsEqual(a: EncoderConfig, b: EncoderConfig): boolean {
  return (
    a.videoCodec === b.videoCodec &&
    a.bitDepth === b.bitDepth &&
    a.crf === b.crf &&
    a.encoderPreset === b.encoderPreset &&
    a.av1FilmGrain === b.av1FilmGrain &&
    a.maxResolution === b.maxResolution &&
    a.maxFps === b.maxFps &&
    a.fpsMode === b.fpsMode &&
    a.audioCodec === b.audioCodec &&
    a.audioBitrateKbps === b.audioBitrateKbps &&
    a.container === b.container &&
    a.faststart === b.faststart &&
    a.keepSubtitles === b.keepSubtitles &&
    a.keepChapters === b.keepChapters &&
    a.keepMetadata === b.keepMetadata &&
    a.denoise === b.denoise &&
    a.deinterlace === b.deinterlace
  );
}

export function formatBitrate(kbps: number | null | undefined): string {
  if (kbps == null || !Number.isFinite(kbps) || kbps <= 0) return '—';
  if (kbps >= 1000) {
    const mbps = kbps / 1000;
    return `${mbps >= 10 ? mbps.toFixed(1) : mbps.toFixed(2)} Mbps`;
  }
  return `${Math.round(kbps)} kbps`;
}

export interface JsEfficiencyMetrics {
  bloatRatio: number;
  estSavableBytes: number;
  isAlreadyAv1: boolean;
}

export function computeEfficiencyJs(probe: MediaProbe, config: EncoderConfig): JsEfficiencyMetrics {
  const codec = (probe.videoCodec || '').toLowerCase();
  const isAv1 = codec === 'av1';
  const alreadyCompactAv1 = isAv1 && (probe.encodedBySquash || probe.bitrateKbps <= 1150);

  if (!probe.hasVideo || probe.durationSec <= 0.1 || probe.bitrateKbps <= 0) {
    return { bloatRatio: 0, estSavableBytes: 0, isAlreadyAv1: alreadyCompactAv1 };
  }
  if (alreadyCompactAv1) {
    return { bloatRatio: 0.05, estSavableBytes: 0, isAlreadyAv1: true };
  }

  let codecPenalty = 1.35;
  if (isAv1) codecPenalty = 0.12;
  else if (codec === 'hevc' || codec === 'h265' || codec === 'vp9') codecPenalty = 0.78;
  else if (codec === 'h264' || codec === 'avc') codecPenalty = 1.0;
  else if (!codec) codecPenalty = 0.5;

  const srcW = Math.max(320, probe.width || 1920);
  const srcH = Math.max(240, probe.height || 1080);
  const srcFps = probe.fps > 1 ? Math.min(120, Math.max(12, probe.fps)) : 30;

  const capH = Number.parseInt(config.maxResolution, 10);
  let tgtW = srcW;
  let tgtH = srcH;
  if (Number.isFinite(capH) && srcH > capH) {
    const s = capH / srcH;
    tgtW = Math.max(160, srcW * s);
    tgtH = capH;
  }
  const capFps = Number.parseInt(config.maxFps, 10);
  const tgtFps = Number.isFinite(capFps) && srcFps > capFps + 0.5 ? capFps : srcFps;

  const tgtPixels = Math.max(1, tgtW * tgtH);
  const resFactor = Math.min(3.0, Math.max(0.15, Math.pow(tgtPixels / 2_073_600, 0.72)));
  const fpsFactor = Math.min(1.8, Math.max(0.65, Math.pow(tgtFps / 30, 0.45)));

  let crfFactor = 0.15;
  if (config.videoCodec === 'libsvtav1') {
    crfFactor = Math.min(2.8, Math.max(0.45, Math.pow(2, (46 - config.crf) / 10)));
  } else if (config.videoCodec === 'libx265') {
    crfFactor = Math.min(2.8, Math.max(0.5, Math.pow(2, (28 - config.crf) / 6)));
  }

  const audioKbps = probe.hasAudio
    ? probe.audioBitrateKbps > 0
      ? Math.min(384, probe.audioBitrateKbps)
      : 160
    : 0;

  const expectedOutKbps = Math.max(140, 920 * resFactor * fpsFactor * crfFactor + audioKbps);
  const bloatRatio = Math.min(80, Math.max(0.05, (probe.bitrateKbps / expectedOutKbps) * codecPenalty));
  const estSavableBytes =
    bloatRatio > 1.12
      ? probe.sizeBytes * Math.min(0.94, Math.max(0, 1 - 1 / bloatRatio))
      : 0;

  return { bloatRatio, estSavableBytes, isAlreadyAv1: false };
}
