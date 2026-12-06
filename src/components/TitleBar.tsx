import { ArrowDownToLine, Cpu, Minus, Settings, Square, X } from 'lucide-react';
import { bridge } from '../lib/bridge';
import type { SystemProfile, UpdateInfo } from '../types';

interface TitleBarProps {
  system: SystemProfile;
  effectiveConcurrency: number;
  updateInfo: UpdateInfo | null;
  onOpenSettings: (tab?: 'output' | 'performance' | 'updates') => void;
}

export function TitleBar({
  system,
  effectiveConcurrency,
  updateInfo,
  onOpenSettings,
}: TitleBarProps) {
  const hwTooltip = [
    `CPU: ${system.cpuName} (${system.physicalCores}c / ${system.logicalCores}t)`,
    `RAM: ${system.totalRamGb.toFixed(0)} GB`,
    system.gpuName ? `GPU: ${system.gpuName}` : null,
    `Auto: ${system.recommendedReason}`,
    system.ffmpegVersion ? `FFmpeg: ${system.ffmpegVersion}` : 'FFmpeg: Not found',
  ]
    .filter(Boolean)
    .join('\n');

  const shortCpu = system.cpuName
    .replace(/^Intel\s+Core\s+/i, '')
    .replace(/^AMD\s+Ryzen\s+/i, 'Ryzen ')
    .trim();

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="tb-left" data-tauri-drag-region>
        <div className="brand" data-tauri-drag-region>
          <span className="brand-icon" aria-hidden="true">
            <svg width="14" height="14" viewBox="0 0 32 32" fill="none">
              <path
                d="M5 9h22M9 16h14M13 23h6"
                stroke="#34d399"
                strokeWidth="3.2"
                strokeLinecap="square"
              />
            </svg>
          </span>
          <span>Squash Box</span>
          <span className="ver-tag">v{system.appVersion}</span>
        </div>

        <div className="hw-pill" title={hwTooltip} data-tauri-drag-region>
          <Cpu size={12} color="#34d399" />
          <span>
            {shortCpu} · {effectiveConcurrency}× worker{effectiveConcurrency > 1 ? 's' : ''}
          </span>
        </div>
      </div>

      <div className="tb-right">
        {updateInfo?.hasUpdate && (
          <button
            type="button"
            className="btn btn-sm btn-primary"
            onClick={() => onOpenSettings('updates')}
            title={`Update available: v${updateInfo.latestVersion}`}
          >
            <ArrowDownToLine size={12} />
            v{updateInfo.latestVersion}
          </button>
        )}

        <button
          type="button"
          className="btn btn-sm btn-ghost"
          onClick={() => onOpenSettings('output')}
          title="Settings & Updates"
          aria-label="Open Settings"
        >
          <Settings size={14} />
          <span>Settings</span>
        </button>

        <div className="win-controls">
          <button
            type="button"
            className="win-btn"
            onClick={() => bridge.windowControls.minimize()}
            aria-label="Minimize"
            title="Minimize"
          >
            <Minus size={14} />
          </button>
          <button
            type="button"
            className="win-btn"
            onClick={() => bridge.windowControls.toggleMaximize()}
            aria-label="Maximize"
            title="Maximize"
          >
            <Square size={11} />
          </button>
          <button
            type="button"
            className="win-btn close"
            onClick={() => bridge.windowControls.close()}
            aria-label="Close"
            title="Close"
          >
            <X size={14} />
          </button>
        </div>
      </div>
    </header>
  );
}
