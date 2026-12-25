import type { ComponentChildren } from 'preact';
import { useEffect } from 'preact/hooks';
import { t } from '../i18n';
import styles from './Modal.module.css';

export interface ModalProps {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ComponentChildren;
  footer?: ComponentChildren;
  maxWidth?: number;
}

export function Modal({
  open,
  title,
  onClose,
  children,
  footer,
  maxWidth = 560,
}: ModalProps) {
  useEffect(() => {
    if (!open) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div
      class={styles.backdrop}
      onClick={(ev) => {
        if (ev.target === ev.currentTarget) onClose();
      }}
    >
      <div
        class={styles.dialog}
        style={{ maxWidth: `${maxWidth}px` }}
        role="dialog"
        aria-modal="true"
        aria-label={title}
      >
        <header class={styles.header}>
          <h3 class={styles.title}>{title}</h3>
          <button
            type="button"
            class={styles.closeBtn}
            onClick={onClose}
            aria-label={t('app.close')}
          >
            ×
          </button>
        </header>
        <div class={styles.body}>{children}</div>
        {footer && <footer class={styles.footer}>{footer}</footer>}
      </div>
    </div>
  );
}
