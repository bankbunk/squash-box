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
