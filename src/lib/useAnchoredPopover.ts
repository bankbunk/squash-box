import { useCallback, useEffect, useId, useRef, useState } from 'react';

interface UseAnchoredPopoverOptions {
  align?: 'start' | 'end';
}

/**
 * Coordinates a native HTML `popover="auto"` overlay tethered to a trigger button.
 * Uses CSS Anchor Positioning natively when supported (`@supports (position-area: block-end)`)
 * and applies a viewport-clamped JS fixed-coordinate fallback only when anchor positioning is unsupported.
 */
export function useAnchoredPopover(options: UseAnchoredPopoverOptions = {}) {
  const align = options.align ?? 'start';
  const rawId = useId();
  const safeId = rawId.replace(/[^a-zA-Z0-9_-]/g, '');
  const popoverId = `pop_${safeId}`;
  const triggerId = `trg_${safeId}`;
  const anchorName = `--anc-${safeId}`;

  const triggerRef = useRef<HTMLButtonElement>(null);
  const popoverRef = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);

  const supportsAnchor =
    typeof CSS !== 'undefined' &&
    typeof CSS.supports === 'function' &&
    CSS.supports('position-area: block-end');

  const positionFallback = useCallback(() => {
    if (supportsAnchor) return;
    const trg = triggerRef.current;
    const pop = popoverRef.current;
    if (!trg || !pop) return;

    const r = trg.getBoundingClientRect();
    const pr = pop.getBoundingClientRect();
    const gap = 6;
    const vw = window.innerWidth;
    const vh = window.innerHeight;

    let top = r.bottom + gap;
    if (top + pr.height > vh - 8 && r.top - gap - pr.height >= 8) {
      top = r.top - gap - pr.height;
    } else {
      top = Math.max(8, Math.min(top, vh - pr.height - 8));
    }

    let left = align === 'end' ? r.right - pr.width : r.left;
    left = Math.max(8, Math.min(left, vw - pr.width - 8));

    pop.style.left = `${Math.round(left)}px`;
    pop.style.top = `${Math.round(top)}px`;
  }, [align, supportsAnchor]);

  useEffect(() => {
    const pop = popoverRef.current;
    if (!pop) return;

    const onToggle = (ev: Event) => {
      const te = ev as ToggleEvent;
      const isNowOpen = te.newState === 'open';
      setOpen(isNowOpen);
      if (isNowOpen) {
        positionFallback();
      }
    };
    pop.addEventListener('toggle', onToggle);

    const onResize = () => {
      if (pop.matches(':popover-open')) {
        positionFallback();
      }
    };
    window.addEventListener('resize', onResize);

    return () => {
      pop.removeEventListener('toggle', onToggle);
      window.removeEventListener('resize', onResize);
    };
  }, [positionFallback]);

  const close = useCallback(() => {
    const pop = popoverRef.current;
    if (pop && pop.matches(':popover-open')) {
      pop.hidePopover();
    }
  }, []);

  const triggerStyle = supportsAnchor
    ? ({ anchorName } as React.CSSProperties)
    : undefined;

  const popoverStyle = supportsAnchor
    ? ({ positionAnchor: anchorName } as React.CSSProperties)
    : undefined;

  return {
    popoverId,
    triggerId,
    triggerRef,
    popoverRef,
    open,
    close,
    triggerStyle,
    popoverStyle,
    alignClass: align === 'end' ? 'pop-end' : 'pop-start',
  };
}
