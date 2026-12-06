import { useEffect, type RefObject } from 'react';

/**
 * Syncs a React boolean with native HTMLDialogElement.showModal() and adds
 * a standards-compliant pointerdown+pointerup light-dismiss fallback when
 * `closedBy` is unsupported.
 */
export function useModalDialog(
  ref: RefObject<HTMLDialogElement | null>,
  open: boolean,
  onClose: () => void,
  lightDismiss = true,
) {
  useEffect(() => {
    const dlg = ref.current;
    if (!dlg) return;
    if (open && !dlg.open) {
      dlg.showModal();
      const target = dlg.querySelector<HTMLElement>('[data-autofocus]');
      if (target) target.focus({ preventScroll: true });
    } else if (!open && dlg.open) {
      dlg.close();
    }
  }, [ref, open]);

  useEffect(() => {
    const dlg = ref.current;
    if (!dlg) return;

    const handleClose = () => {
      dlg.returnValue = '';
      onClose();
    };
    dlg.addEventListener('close', handleClose);

    let cleanupPointer = () => {};
    if (lightDismiss && !('closedBy' in HTMLDialogElement.prototype)) {
      const outside = (e: PointerEvent) => {
        const r = dlg.getBoundingClientRect();
        return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
      };
      let pressedOutside = false;
      const onDown = (e: PointerEvent) => {
        pressedOutside = outside(e);
      };
      const onUp = (e: PointerEvent) => {
        if (pressedOutside && outside(e)) {
          dlg.close();
        }
        pressedOutside = false;
      };
      dlg.addEventListener('pointerdown', onDown);
      dlg.addEventListener('pointerup', onUp);
      cleanupPointer = () => {
        dlg.removeEventListener('pointerdown', onDown);
        dlg.removeEventListener('pointerup', onUp);
      };
    }

    return () => {
      dlg.removeEventListener('close', handleClose);
      cleanupPointer();
    };
  }, [ref, onClose, lightDismiss]);
}
