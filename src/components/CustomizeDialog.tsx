import { useEffect, useId, useRef, useState } from 'react';
import { Bookmark, Check, Pencil, Plus, Save, Trash2, X } from 'lucide-react';
import { configsEqual, describeConfigShort } from '../lib/format';
import { useModalDialog } from '../lib/useModalDialog';
import { PRESETS, type AppSettings, type CustomPreset, type EncoderConfig } from '../types';

interface CustomizeDialogProps {
  open: boolean;
  startSaveMode?: boolean;
  settings: AppSettings;
  onChange: (next: AppSettings) => void;
  onNotify: (msg: string, kind?: 'ok' | 'err') => void;
  onClose: () => void;
}

export function CustomizeDialog({
  open,
  startSaveMode = false,
  settings,
  onChange,
  onNotify,
  onClose,
}: CustomizeDialogProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const nameInputRef = useRef<HTMLInputElement>(null);
  const titleId = useId();
  useModalDialog(ref, open, onClose, true);

  const [nameMode, setNameMode] = useState<'none' | 'save_new' | 'rename'>('none');
  const [draftName, setDraftName] = useState('');

  const cfg = settings.config;
  const isAv1 = cfg.videoCodec === 'libsvtav1';
  const isAudioOnly = cfg.videoCodec === 'none';

  const activeCustom =
    settings.presetId === 'custom' && settings.activeCustomPresetId
      ? settings.customPresets.find((p) => p.id === settings.activeCustomPresetId) ?? null
      : null;

  const isModified = activeCustom != null && !configsEqual(cfg, activeCustom.config);

  const activeBuiltin =
    settings.presetId !== 'custom'
      ? PRESETS.find((p) => p.id === settings.presetId) ?? null
      : null;

  useEffect(() => {
    if (open && startSaveMode) {
      setNameMode('save_new');
      setDraftName('');
      window.setTimeout(() => nameInputRef.current?.focus(), 30);
    } else if (!open) {
      setNameMode('none');
      setDraftName('');
    }
  }, [open, startSaveMode]);

  const patchConfig = (partial: Partial<EncoderConfig>) => {
    onChange({
      ...settings,
      presetId: 'custom',
      // Keep activeCustomPresetId attached while tweaking so user can 1-click Update or Save as New
      activeCustomPresetId: activeCustom ? activeCustom.id : null,
      config: { ...cfg, ...partial },
    });
  };

  const openSaveNew = () => {
    setNameMode('save_new');
    setDraftName('');
    window.setTimeout(() => nameInputRef.current?.focus(), 20);
  };

  const openRename = () => {
    if (!activeCustom) return;
    setNameMode('rename');
    setDraftName(activeCustom.name);
    window.setTimeout(() => {
      nameInputRef.current?.focus();
      nameInputRef.current?.select();
    }, 20);
  };

  const commitName = () => {
    const trimmed = draftName.trim();
    if (!trimmed) {
      onNotify('Enter a preset name first.', 'err');
      return;
    }

    if (nameMode === 'rename' && activeCustom) {
      const nextList = settings.customPresets.map((p) =>
        p.id === activeCustom.id ? { ...p, name: trimmed } : p,
      );
      onChange({ ...settings, customPresets: nextList });
      onNotify(`Renamed preset to "${trimmed}"`);
      setNameMode('none');
      return;
    }

    const dup = settings.customPresets.find(
      (p) => p.name.toLowerCase() === trimmed.toLowerCase(),
    );
    if (dup) {
      const nextList = settings.customPresets.map((p) =>
        p.id === dup.id ? { ...p, name: trimmed, config: { ...cfg } } : p,
      );
      onChange({
        ...settings,
        presetId: 'custom',
        activeCustomPresetId: dup.id,
        customPresets: nextList,
      });
      onNotify(`Updated existing preset "${trimmed}"`);
    } else {
      const id = `cp_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 6)}`;
      const created: CustomPreset = { id, name: trimmed, config: { ...cfg } };
      onChange({
        ...settings,
        presetId: 'custom',
        activeCustomPresetId: id,
        customPresets: [...settings.customPresets, created],
      });
      onNotify(`Saved preset "${trimmed}"`);
    }
    setNameMode('none');
    setDraftName('');
  };

  const updateActiveCustom = () => {
    if (!activeCustom) return;
    const nextList = settings.customPresets.map((p) =>
      p.id === activeCustom.id ? { ...p, config: { ...cfg } } : p,
    );
    onChange({
      ...settings,
      presetId: 'custom',
      activeCustomPresetId: activeCustom.id,
      customPresets: nextList,
    });
    onNotify(`Updated "${activeCustom.name}"`);
  };

  const deleteActiveCustom = () => {
    if (!activeCustom) return;
    const nextList = settings.customPresets.filter((p) => p.id !== activeCustom.id);
    onChange({
      ...settings,
      activeCustomPresetId: null,
      customPresets: nextList,
    });
    onNotify(`Deleted preset "${activeCustom.name}"`);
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
        <div className="preset-bar">
          {nameMode !== 'none' ? (
            <div className="preset-name-form">
              <input
                ref={nameInputRef}
                className="input"
                value={draftName}
                maxLength={48}
                placeholder={
                  nameMode === 'rename'
                    ? 'New preset name…'
                    : 'Preset name (e.g. ASMR 720p CRF 48)…'
                }
                onChange={(e) => setDraftName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault();
                    commitName();
                  } else if (e.key === 'Escape') {
                    e.stopPropagation();
                    setNameMode('none');
                  }
                }}
              />
              <button type="button" className="btn btn-sm btn-primary" onClick={commitName}>
                <Check size={12} />
                <span>{nameMode === 'rename' ? 'Rename' : 'Save'}</span>
              </button>
              <button
                type="button"
                className="btn btn-sm btn-ghost"
                onClick={() => setNameMode('none')}
              >
                Cancel
              </button>
            </div>
          ) : (
            <div className="preset-bar-row">
              <div className="preset-bar-info">
                <span className="preset-bar-label">
                  <Bookmark size={12} color={activeCustom ? '#34d399' : '#9ba4b5'} />
                  <span>
                    {activeCustom
                      ? activeCustom.name
                      : activeBuiltin
                        ? `Built-in: ${activeBuiltin.name}`
                        : 'Unsaved Custom'}
                  </span>
                  {isModified && <span className="badge amber">Modified</span>}
                </span>
                <span className="field-hint mono">{describeConfigShort(cfg)}</span>
              </div>

              <div className="preset-bar-actions">
                {activeCustom && isModified && (
                  <button
                    type="button"
                    className="btn btn-xs btn-primary"
                    onClick={updateActiveCustom}
                    title={`Overwrite "${activeCustom.name}" with current settings`}
                  >
                    <Save size={11} />
                    <span>Update</span>
                  </button>
                )}
                <button
                  type="button"
                  className={`btn btn-xs ${!activeCustom ? 'btn-primary' : ''}`}
                  onClick={openSaveNew}
                  title="Save these encoder settings as a reusable named preset"
                >
                  <Plus size={11} />
                  <span>Save as Preset</span>
                </button>
                {activeCustom && (
                  <>
                    <button
                      type="button"
                      className="btn btn-xs btn-ghost"
                      onClick={openRename}
                      title="Rename this saved preset"
                      aria-label="Rename preset"
                    >
                      <Pencil size={11} />
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs btn-ghost"
                      onClick={deleteActiveCustom}
                      title="Delete this saved preset"
                      aria-label="Delete preset"
                    >
                      <Trash2 size={11} color="#fda4af" />
                    </button>
                  </>
                )}
              </div>
            </div>
          )}
        </div>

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
        <span className="field-hint">Saved presets persist in portable settings.json</span>
        <button type="button" className="btn btn-primary" onClick={onClose} data-autofocus>
          Done
        </button>
      </div>
    </dialog>
  );
}
