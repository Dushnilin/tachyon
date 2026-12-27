import { tr } from '../i18n';
import { dismissToast, useToasts } from '../store/toastStore';

export function ToastHost() {
  const toasts = useToasts();
  if (toasts.length === 0) return null;

  return (
    <div class="toast-container" aria-live="polite" aria-atomic="false">
      {toasts.map((toast) => {
        const normalizedKind = toast.kind === 'warn' ? 'warning' : toast.kind;
        return (
          <div
            key={toast.id}
            class={`toast visible toast-${normalizedKind}`}
            role="status"
            onClick={() => dismissToast(toast.id)}
          >
            <span class={`toast-dot toast-dot-${normalizedKind}`} aria-hidden="true" />
            <span class="toast-text">{toast.message}</span>
            <button
              type="button"
              class="toast-close"
              aria-label={tr('Закрыть уведомление', 'Dismiss notification')}
              onClick={(event) => {
                event.stopPropagation();
                dismissToast(toast.id);
              }}
            >
              ×
            </button>
          </div>
        );
      })}
    </div>
  );
}
