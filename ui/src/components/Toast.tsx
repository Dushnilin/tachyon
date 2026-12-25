import { dismissToast, toasts } from './toastStore';
import styles from './Toast.module.css';

export function ToastHost() {
  const list = toasts.value;
  if (list.length === 0) return null;
  return (
    <div class={styles.host} role="status" aria-live="polite">
      {list.map((item) => (
        <div
          key={item.id}
          class={`${styles.toast} ${styles[item.tone]}`}
          onClick={() => dismissToast(item.id)}
        >
          <span>{item.message}</span>
        </div>
      ))}
    </div>
  );
}
