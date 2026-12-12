import { Bookmark, Check, ChevronDown, Layers, Plus, SlidersHorizontal, Trash2 } from 'lucide-react';
import { configsEqual, describeConfigShort } from '../lib/format';
import { useAnchoredPopover } from '../lib/useAnchoredPopover';
import { PRESETS, type AppSettings, type CustomPreset, type PresetId } from '../types';

interface PresetDropdownProps {
  settings: AppSettings;
  onSelectBuiltin: (id: Exclude<PresetId, 'custom'>) => void;
  onSelectCustom: (preset: CustomPreset) => void;
  onEditCustom: (preset: CustomPreset) => void;
  onDeleteCustom: (preset: CustomPreset) => void;
  onOpenCustomize: (startSave?: boolean) => void;
}

export function PresetDropdown({
  settings,
  onSelectBuiltin,
  onSelectCustom,
  onEditCustom,
  onDeleteCustom,
  onOpenCustomize,
}: PresetDropdownProps) {
  const pop = useAnchoredPopover({ align: 'start' });

  const activeBuiltin =
    settings.presetId !== 'custom'
      ? PRESETS.find((p) => p.id === settings.presetId) ?? null
      : null;

  const activeCustom =
    settings.presetId === 'custom' && settings.activeCustomPresetId
      ? settings.customPresets.find((p) => p.id === settings.activeCustomPresetId) ?? null
      : null;

  const isCustomModified =
    activeCustom != null && !configsEqual(settings.config, activeCustom.config);

  const isUnsavedCustom = settings.presetId === 'custom' && !activeCustom;

  const activeLabel = activeBuiltin
    ? activeBuiltin.name
    : activeCustom
      ? activeCustom.name
      : 'Custom';

  const activeSpec = describeConfigShort(settings.config);

  return (
    <div className="popover-wrap">
      <button
        ref={pop.triggerRef}
        id={pop.triggerId}
        type="button"
        popoverTarget={pop.popoverId}
        className={`preset-trigger ${pop.open ? 'open' : ''} ${isUnsavedCustom || isCustomModified ? 'modified' : ''}`}
        style={pop.triggerStyle}
        aria-expanded={pop.open}
        aria-controls={pop.popoverId}
        title="Switch encoding preset or load a saved custom preset"
      >
        {activeCustom ? (
          <Bookmark size={12} color="#34d399" />
        ) : (
          <Layers size={12} color={isUnsavedCustom ? '#fbbf24' : '#34d399'} />
        )}
        <span className="preset-trigger-name">
          {activeLabel}
          {isCustomModified && <span className="preset-mod-dot" title="Modified from saved preset"> *</span>}
        </span>
        <span className="preset-trigger-spec mono">{activeSpec}</span>
        <ChevronDown size={13} className="preset-caret" />
      </button>

      <div
        ref={pop.popoverRef}
        id={pop.popoverId}
        popover="auto"
        className={`pop-panel preset-pop ${pop.alignClass}`}
        style={pop.popoverStyle}
        aria-labelledby={pop.triggerId}
      >
        <div className="pop-section-label">Built-in Presets</div>
        <div className="pop-list">
          {PRESETS.map((p) => {
            const selected = settings.presetId === p.id;
            return (
              <button
                key={p.id}
                type="button"
                className={`pop-item ${selected ? 'selected' : ''}`}
                onClick={() => {
                  onSelectBuiltin(p.id);
                  pop.close();
                }}
              >
                <span className="pop-check" aria-hidden="true">
                  {selected && <Check size={13} color="#34d399" />}
                </span>
                <span className="pop-item-body">
                  <span className="pop-item-top">
                    <span className="pop-item-title">{p.name}</span>
                    <span className="pop-tag">{p.tag}</span>
                  </span>
                  <span className="pop-item-sub mono">{describeConfigShort(p.config)}</span>
                </span>
              </button>
            );
          })}
        </div>

        <hr className="pop-sep" aria-hidden="true" />

        <div className="pop-section-row">
          <span className="pop-section-label" style={{ padding: 0 }}>
            Saved Presets ({settings.customPresets.length})
          </span>
        </div>

        {settings.customPresets.length === 0 ? (
          <div className="pop-empty">
            No saved custom presets yet. Tweak encoder settings and save them for instant reuse.
          </div>
        ) : (
          <div className="pop-list scroller" style={{ maxHeight: 210, overflowY: 'auto' }}>
            {settings.customPresets.map((cp) => {
              const selected =
                settings.presetId === 'custom' && settings.activeCustomPresetId === cp.id;
              return (
                <div key={cp.id} className={`pop-item-row ${selected ? 'selected' : ''}`}>
                  <button
                    type="button"
                    className={`pop-item ${selected ? 'selected' : ''}`}
                    onClick={() => {
                      onSelectCustom(cp);
                      pop.close();
                    }}
                  >
                    <span className="pop-check" aria-hidden="true">
                      {selected && <Check size={13} color="#34d399" />}
                    </span>
                    <span className="pop-item-body">
                      <span className="pop-item-top">
                        <span className="pop-item-title">{cp.name}</span>
                        {selected && isCustomModified && (
                          <span className="pop-tag warn">Modified</span>
                        )}
                      </span>
                      <span className="pop-item-sub mono">{describeConfigShort(cp.config)}</span>
                    </span>
                  </button>
                  <div className="pop-item-actions">
                    <button
                      type="button"
                      className="pop-mini-btn"
                      onClick={(e) => {
                        e.stopPropagation();
                        pop.close();
                        onEditCustom(cp);
                      }}
                      title={`Edit "${cp.name}"`}
                      aria-label={`Edit ${cp.name}`}
                    >
                      <SlidersHorizontal size={11} />
                    </button>
                    <button
                      type="button"
                      className="pop-mini-btn danger"
                      onClick={(e) => {
                        e.stopPropagation();
                        onDeleteCustom(cp);
                      }}
                      title={`Delete "${cp.name}"`}
                      aria-label={`Delete ${cp.name}`}
                    >
                      <Trash2 size={11} />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}

        <hr className="pop-sep" aria-hidden="true" />

        <div className="pop-list">
          <button
            type="button"
            className="pop-item accent"
            onClick={() => {
              pop.close();
              onOpenCustomize(true);
            }}
          >
            <span className="pop-check" aria-hidden="true">
              <Plus size={13} />
            </span>
            <span className="pop-item-title">Save current settings as preset…</span>
          </button>
        </div>
      </div>
    </div>
  );
}
