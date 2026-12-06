import { useId, useRef } from 'react';
import { X } from 'lucide-react';
import { useModalDialog } from '../lib/useModalDialog';
import type { AppSettings, EncoderConfig } from '../types';

interface CustomizeDialogProps {
  open: boolean;
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  onClose: () => void;
}

export function CustomizeDialog({ open, settings, onChange, onClose }: CustomizeDialogProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  useModalDialog(ref, open, onClose, true);

  const cfg = settings.config;
  const isAv1 = cfg.videoCodec === 'libsvtav1';
  const isAudioOnly = cfg.videoCodec === 'none';

  const patchConfig = (partial: Partial<EncoderConfig>) => {
    onChange({
      ...settings,
      presetId: 'custom',
      config: { ...cfg, ...partial },
    });
  };

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      {...({ closedby: 'any' } as Record<string, string>)}
    >
      <div className="dlg-head">
        <h1 id={titleId} className="dlg-title">
          Customize Encoder
        </h1>
        <button
          type="button"
          className="btn btn-icon btn-ghost"
          onClick={onClose}
          aria-label="Close"
        >
          <X size={15} />
        </button>
      </div>

      <div className="dlg-body scroller">
        <div className="form-grid">
          <label className="field">
            <span className="field-label">Video Encoder</span>
            <select
              className="select"
              value={cfg.videoCodec}
              onChange={(e) => {
                const vc = e.target.value as EncoderConfig['videoCodec'];
                if (vc === 'libsvtav1') {
                  patchConfig({ videoCodec: vc, crf: 46, encoderPreset: '6', container: 'mp4' });
                } else if (vc === 'libx265') {
                  patchConfig({ videoCodec: vc, crf: 28, encoderPreset: 'medium', container: 'mp4' });
                } else {
                  patchConfig({ videoCodec: vc, container: 'm4a' });
                }
              }}
            >
              <option value="libsvtav1">SVT-AV1-Essential (10-bit · Smallest)</option>
              <option value="libx265">HEVC / x265 (10-bit · Legacy Apple)</option>
              <option value="none">Audio Only (Strip Video)</option>
            </select>
          </label>

          <label className="field">
            <span className="field-label">Container</span>
            <select
              className="select"
              value={cfg.container}
              onChange={(e) =>
                patchConfig({ container: e.target.value as EncoderConfig['container'] })
              }
            >
              {isAudioOnly ? (
                <option value="m4a">M4A (Universal audio)</option>
              ) : (
                <>
                  <option value="mp4">MP4 (+faststart)</option>
                  <option value="mkv">MKV (All subtitles & audio)</option>
                </>
              )}
            </select>
          </label>
        </div>

        {!isAudioOnly && (
          <>
            <div className="form-grid">
              <div className="field">
                <span className="field-label">
                  <span>Quality (CRF)</span>
                  <span className="field-hint">Lower = sharper · Higher = smaller</span>
                </span>
                <div className="range-row">
                  <input
                    type="range"
                    min={isAv1 ? 24 : 18}
                    max={isAv1 ? 56 : 36}
                    value={cfg.crf}
                    onChange={(e) => patchConfig({ crf: Number(e.target.value) })}
                  />
                  <span className="range-num">CRF {cfg.crf}</span>
                </div>
              </div>

              <label className="field">
                <span className="field-label">
                  <span>Speed Preset</span>
                  <span className="field-hint">Slower = better compression</span>
                </span>
                {isAv1 ? (
                  <select
                    className="select"
                    value={cfg.encoderPreset}
                    onChange={(e) => patchConfig({ encoderPreset: e.target.value })}
                  >
                    <option value="4">P4 — Slow · Best compression</option>
                    <option value="5">P5 — Tight (AV1 Tiny default)</option>
                    <option value="6">P6 — Balanced (AV1 Essential default)</option>
                    <option value="7">P7 — Fast</option>
                    <option value="8">P8 — Very Fast</option>
                  </select>
                ) : (
                  <select
                    className="select"
                    value={cfg.encoderPreset}
                    onChange={(e) => patchConfig({ encoderPreset: e.target.value })}
                  >
                    <option value="slow">Slow</option>
                    <option value="medium">Medium (Default)</option>
                    <option value="fast">Fast</option>
                  </select>
                )}
              </label>
            </div>

            <div className="form-grid">
              <label className="field">
                <span className="field-label">Max Resolution</span>
                <select
                  className="select"
                  value={cfg.maxResolution}
                  onChange={(e) => patchConfig({ maxResolution: e.target.value })}
                >
                  <option value="source">Keep Original Resolution</option>
                  <option value="2160">Cap at 2160p (4K)</option>
                  <option value="1440">Cap at 1440p</option>
                  <option value="1080">Cap at 1080p (Default)</option>
                  <option value="720">Cap at 720p</option>
                  <option value="480">Cap at 480p</option>
                </select>
              </label>

              <label className="field">
                <span className="field-label">Frame Rate Cap</span>
                <select
                  className="select"
                  value={cfg.maxFps}
                  onChange={(e) => patchConfig({ maxFps: e.target.value })}
                >
                  <option value="source">Keep Original FPS</option>
                  <option value="60">Peak 60 fps</option>
                  <option value="30">Peak 30 fps (Default)</option>
                  <option value="24">Peak 24 fps</option>
                </select>
              </label>
            </div>

            <div className="form-grid">
              {isAv1 && (
                <div className="field">
                  <span className="field-label">
                    <span>AV1 Film Grain Synthesis</span>
                    <span className="field-hint">0 = Off (recommended)</span>
                  </span>
                  <div className="range-row">
                    <input
                      type="range"
                      min={0}
                      max={30}
                      value={cfg.av1FilmGrain}
                      onChange={(e) => patchConfig({ av1FilmGrain: Number(e.target.value) })}
                    />
                    <span className="range-num">
                      {cfg.av1FilmGrain === 0 ? 'Off' : cfg.av1FilmGrain}
                    </span>
                  </div>
                </div>
              )}

              <label className="field">
                <span className="field-label">Denoise Filter</span>
                <select
                  className="select"
                  value={cfg.denoise}
                  onChange={(e) =>
                    patchConfig({ denoise: e.target.value as EncoderConfig['denoise'] })
                  }
                >
                  <option value="off">Off (Sharpest)</option>
                  <option value="light">Light (hqdn3d)</option>
                  <option value="medium">Medium (Noisy footage)</option>
                </select>
              </label>
            </div>
          </>
        )}

        <div className="form-grid">
          <label className="field">
            <span className="field-label">Audio Track</span>
            <select
              className="select"
              value={cfg.audioCodec}
              onChange={(e) =>
                patchConfig({ audioCodec: e.target.value as EncoderConfig['audioCodec'] })
              }
            >
              <option value="copy">Copy Original Untouched (Default)</option>
              <option value="aac">AAC Stereo</option>
              <option value="libopus">Opus</option>
              <option value="none">Strip Audio</option>
            </select>
          </label>

          {cfg.audioCodec !== 'copy' && cfg.audioCodec !== 'none' && (
            <label className="field">
              <span className="field-label">Audio Bitrate</span>
              <select
                className="select"
                value={cfg.audioBitrateKbps}
                onChange={(e) => patchConfig({ audioBitrateKbps: Number(e.target.value) })}
              >
                <option value={96}>96 kbps</option>
                <option value={128}>128 kbps</option>
                <option value={160}>160 kbps</option>
                <option value={192}>192 kbps</option>
                <option value={256}>256 kbps</option>
              </select>
            </label>
          )}
        </div>

        <div className="stack-sm">
          <label className="check-line">
            <input
              type="checkbox"
              checked={cfg.keepSubtitles}
              onChange={(e) => patchConfig({ keepSubtitles: e.target.checked })}
            />
            <span>
              Keep text subtitles
              <span className="check-desc">Converts SRT/ASS cleanly into mov_text for MP4 or copies into MKV.</span>
            </span>
          </label>
          <label className="check-line">
            <input
              type="checkbox"
              checked={cfg.keepMetadata}
              onChange={(e) => patchConfig({ keepMetadata: e.target.checked })}
            />
            <span>Preserve chapters & source metadata</span>
          </label>
        </div>
      </div>

      <div className="dlg-foot">
        <span className="field-hint">Changes are automatically saved in settings.json</span>
        <button type="button" className="btn btn-primary" onClick={onClose} data-autofocus>
          Done
        </button>
      </div>
    </dialog>
  );
}
