import { tr } from '../i18n';
import { closeModal, openModal } from '../store/modalStore';
import { ModalActions } from './Modal';

export interface ConfirmDialogOptions {
  title: string;
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

export function confirmDialog(options: ConfirmDialogOptions): Promise<boolean> {
  return new Promise((resolve) => {
    let settled = false;
    const finish = (value: boolean) => {
      if (settled) return;
      settled = true;
      resolve(value);
    };

    const modalId = openModal({
      title: options.title,
      size: 'sm',
      onClose: () => finish(false),
      content: (
        <div class="ty-stack">
          <p style={{ margin: 0, color: 'var(--text2)', fontSize: '13px', lineHeight: 1.5, whiteSpace: 'pre-line' }}>
            {options.message}
          </p>
          <ModalActions>
            <button
              type="button"
              class="btn"
              onClick={() => {
                finish(false);
                closeModal(modalId);
              }}
            >
              {options.cancelLabel ?? tr('Отмена', 'Cancel')}
            </button>
            <button
              type="button"
              class={`btn ${options.danger ? 'btn-danger' : 'btn-primary'}`}
              onClick={() => {
                finish(true);
                closeModal(modalId);
              }}
            >
              {options.confirmLabel ?? tr('Подтвердить', 'Confirm')}
            </button>
          </ModalActions>
        </div>
      ),
    });
  });
}
