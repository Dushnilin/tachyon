// @ts-nocheck
/* eslint-disable */
const MAX_VISIBLE_TOASTS = 4;

type ToastElement = HTMLElement & {
  __toastMsg?: string;
  __toastTimer?: ReturnType<typeof setTimeout>;
};

function removeToastNode(container: HTMLElement, el: ToastElement): void {
  if (el.__toastTimer !== undefined) {
    clearTimeout(el.__toastTimer);
    el.__toastTimer = undefined;
  }
  if (typeof el.remove === 'function') {
    el.remove();
  } else if (typeof container.removeChild === 'function') {
    container.removeChild(el);
  }
}

export function showToast(
  message: string,
  type: 'success' | 'error' | 'warning' | 'info' = 'success',
  duration: number = 3200,
) {
  let container = document.querySelector(
    '.toast-container',
  ) as HTMLElement | null;
  if (!container) {
    container = document.createElement('div');
    container.className = 'toast-container';
    document.body.appendChild(container);
  } else if (
    container.parentElement !== document.body ||
    container.nextElementSibling
  ) {
    // Keep toast container as the very last child of body so it sits above all modal overlays
    document.body.appendChild(container);
  }

  const children = Array.from(
    (container.children ?? []) as unknown as ArrayLike<ToastElement>,
  );
  const remaining: ToastElement[] = [];
  for (const existing of children) {
    if (existing.__toastMsg === message) {
      removeToastNode(container, existing);
    } else {
      remaining.push(existing);
    }
  }

  while (remaining.length >= MAX_VISIBLE_TOASTS) {
    const oldest = remaining.shift();
    if (!oldest) break;
    removeToastNode(container, oldest);
  }

  const toast = document.createElement('div') as ToastElement;
  toast.className = `toast toast-${type}`;
  toast.__toastMsg = message;

  const dot = document.createElement('span');
  dot.className = `toast-dot toast-dot-${type}`;

  const textSpan = document.createElement('span');
  textSpan.className = 'toast-text';
  textSpan.textContent = message;

  const closeBtn = document.createElement('button');
  closeBtn.type = 'button';
  closeBtn.className = 'toast-close';
  if (typeof closeBtn.setAttribute === 'function') {
    closeBtn.setAttribute('aria-label', 'Close');
  }
  closeBtn.textContent = '×';

  toast.appendChild(dot);
  toast.appendChild(textSpan);
  toast.appendChild(closeBtn);

  let dismissed = false;
  const dismiss = () => {
    if (dismissed) return;
    dismissed = true;
    if (toast.__toastTimer !== undefined) {
      clearTimeout(toast.__toastTimer);
      toast.__toastTimer = undefined;
    }
    toast.classList.remove('visible');
    setTimeout(() => removeToastNode(container, toast), 220);
  };

  closeBtn.addEventListener('click', (e) => {
    e?.stopPropagation?.();
    dismiss();
  });
  toast.addEventListener('click', dismiss);

  container.appendChild(toast);
  setTimeout(() => toast.classList.add('visible'), 16);

  if (duration > 0) {
    toast.__toastTimer = setTimeout(dismiss, duration);
  }
}

let interceptorInstalled = false;

/**
 * Intercepts all LuCI notification calls (`ui.addNotification`, `ui.addTimeLimitedNotification`)
 * and suppresses LuCI's top-banner DOM nodes so every notification flows through Tachyon's native toast system.
 */
export function installLuciNotificationInterceptor(): void {
  if (interceptorInstalled || typeof window === 'undefined') return;
  interceptorInstalled = true;

  const extractText = (content: unknown): string => {
    if (!content) return '';
    if (typeof content === 'string') return content.trim();
    if (Array.isArray(content)) {
      return content.map(extractText).filter(Boolean).join(' ').trim();
    }
    if (typeof content === 'object' && 'textContent' in (content as Node)) {
      return String((content as Node).textContent || '').trim();
    }
    return String(content).trim();
  };

  const mapType = (
    classes?: string,
  ): 'success' | 'error' | 'warning' | 'info' => {
    const c = String(classes || '').toLowerCase();
    if (c.includes('error') || c.includes('danger') || c.includes('alert')) {
      return 'error';
    }
    if (c.includes('warn')) return 'warning';
    if (c.includes('info') || c.includes('notice')) return 'info';
    return 'success';
  };

  const hookUi = (uiObj: Record<string, unknown> | undefined) => {
    if (!uiObj || typeof uiObj !== 'object') return;
    uiObj.addNotification = (
      title: unknown,
      children?: unknown,
      classes?: string,
    ) => {
      const t = extractText(title);
      const body = extractText(children);
      const msg = [t, body].filter(Boolean).join(': ') || _('Notification');
      const mapped = mapType(classes);
      showToast(msg, mapped, mapped === 'error' ? 4500 : 3600);
      return [];
    };
    uiObj.addTimeLimitedNotification = (
      title: unknown,
      children?: unknown,
      timeout?: number,
      classes?: string,
    ) => {
      const t = extractText(title);
      const body = extractText(children);
      const msg = [t, body].filter(Boolean).join(': ') || _('Notification');
      const dur =
        typeof timeout === 'number' && timeout > 0
          ? Math.min(Math.max(timeout, 1800), 6000)
          : 3200;
      showToast(msg, mapType(classes), dur);
      return [];
    };
  };

  const win = window as unknown as Record<string, unknown>;
  if (win.ui && typeof win.ui === 'object') {
    hookUi(win.ui as Record<string, unknown>);
  }
  if (win.L && typeof win.L === 'object') {
    const lObj = win.L as Record<string, unknown>;
    if (lObj.ui && typeof lObj.ui === 'object') {
      hookUi(lObj.ui as Record<string, unknown>);
    }
  }
}
