// @ts-nocheck
/* eslint-disable */
export const MODAL_HIDDEN_EVENT = 'tachyon-modal-hidden';

function hasActiveModalOverlay(): boolean {
  if (typeof document === 'undefined' || !document.body) {
    return false;
  }
  return Boolean(document.body.classList?.contains?.('modal-overlay-active'));
}

export function isModalElementActive(
  el: Element | null | undefined,
  seenActive = false,
): boolean {
  if (!el || !el.isConnected) {
    return false;
  }
  if (seenActive && !hasActiveModalOverlay()) {
    const inOverlay =
      typeof el.closest === 'function'
        ? Boolean(el.closest('#modal_overlay'))
        : true;
    if (inOverlay) {
      return false;
    }
  }
  return true;
}

export function notifyModalHidden(): void {
  if (typeof document !== 'undefined' && typeof CustomEvent === 'function') {
    document.dispatchEvent?.(new CustomEvent(MODAL_HIDDEN_EVENT));
  }
}

export function registerModalCleanup(
  el: Element,
  onClose: () => void,
): () => void {
  if (typeof document === 'undefined' || !document.body) {
    return () => undefined;
  }

  let disposed = false;
  let seenActive = Boolean(el.isConnected && hasActiveModalOverlay());
  let observer: MutationObserver | null = null;

  const dispose = () => {
    if (disposed) return;
    disposed = true;
    observer?.disconnect();
    observer = null;
    document.removeEventListener?.(MODAL_HIDDEN_EVENT, onHidden);
  };

  const onHidden = () => {
    if (disposed) return;
    if (!hasActiveModalOverlay() || !el.isConnected) {
      dispose();
      onClose();
    }
  };

  if (typeof MutationObserver === 'function') {
    observer = new MutationObserver(() => {
      if (disposed) return;
      if (el.isConnected && hasActiveModalOverlay()) {
        seenActive = true;
        return;
      }
      if (seenActive && (!el.isConnected || !hasActiveModalOverlay())) {
        dispose();
        onClose();
      }
    });
    observer.observe(document.body, {
      attributes: true,
      attributeFilter: ['class'],
    });
  }

  document.addEventListener?.(MODAL_HIDDEN_EVENT, onHidden);
  return dispose;
}
