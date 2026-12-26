// @ts-nocheck
/* eslint-disable */
import { renderButton } from '../button/renderButton';
import { copyToClipboard } from '../../helpers/copyToClipboard';
import { downloadAsTxt } from '../../helpers/downloadAsTxt';
import {
  isModalElementActive,
  registerModalCleanup,
} from '../../tachyon/helpers/modalLifecycle';

interface ModalTextContext {
  maskValues: boolean;
}

interface RenderModalOptions {
  getText?: (context: ModalTextContext) => string | Promise<string>;
  maskText?: (text: string) => string;
  refreshMs?: number;
  initialAutoRefresh?: boolean;
  showAutoRefreshToggle?: boolean;
  showMaskValuesToggle?: boolean;
  initialMaskValues?: boolean;
  startAtEnd?: boolean;
  autoRefreshLabel?: string;
  maskValuesLabel?: string;
  extraButtons?: HTMLElement[];
}

export function renderModal(
  text: string,
  name: string,
  options?: RenderModalOptions,
) {
  let rawText = text ?? '';
  let currentText = '';
  let refreshInFlight = false;
  let pendingRefresh = false;
  let pendingForcedRefresh = false;
  let refreshSessionId = 0;
  let timer: ReturnType<typeof setInterval> | undefined;
  let observer: MutationObserver | undefined;
  let disposeLifecycle: (() => void) | undefined;
  let seenOverlayActive = false;
  let hasEverBeenConnected = false;
  let autoRefreshEnabled =
    options?.initialAutoRefresh ?? Boolean(options?.getText);
  let maskValuesEnabled = options?.initialMaskValues ?? true;
  let shouldScrollToBottomOnMount = Boolean(options?.startAtEnd);
  let autoRefreshInput: HTMLInputElement | undefined;
  let maskValuesInput: HTMLInputElement | undefined;

  const getDisplayText = (value: string) => {
    if (maskValuesEnabled && options?.maskText) {
      return options.maskText(value);
    }

    return value;
  };

  const codeEl = E('code', {}, '') as HTMLElement;
  const contentEl = E(
    'pre',
    { class: 'tachyon-partial-modal__content' },
    codeEl,
  ) as HTMLElement;

  const stopRefreshTimer = () => {
    if (timer) {
      clearInterval(timer);
      timer = undefined;
    }
  };

  const destroyLiveRefresh = () => {
    refreshSessionId += 1;
    pendingRefresh = false;
    pendingForcedRefresh = false;
    stopRefreshTimer();

    observer?.disconnect();
    observer = undefined;
    disposeLifecycle?.();
    disposeLifecycle = undefined;
  };

  const scrollToBottom = () => {
    contentEl.scrollTop = contentEl.scrollHeight;
  };

  const scheduleInitialScrollToBottom = () => {
    if (!shouldScrollToBottomOnMount || !body.isConnected) {
      return;
    }

    shouldScrollToBottomOnMount = false;

    requestAnimationFrame(() => {
      scrollToBottom();
    });
  };

  const updateText = (nextText: string) => {
    const normalizedText = nextText ?? '';

    const selection =
      typeof window !== 'undefined' ? window.getSelection?.() : null;
    const hasActiveSelection = Boolean(
      selection &&
        !selection.isCollapsed &&
        (contentEl.contains(selection.anchorNode) ||
          contentEl.contains(selection.focusNode)),
    );
    if (hasActiveSelection && currentText !== '') {
      return;
    }

    const shouldStickToBottom =
      shouldScrollToBottomOnMount ||
      contentEl.scrollTop + contentEl.clientHeight >=
        contentEl.scrollHeight - 16;

    if (normalizedText === currentText) {
      if (shouldStickToBottom) {
        requestAnimationFrame(() => {
          scrollToBottom();
        });
      }

      return;
    }

    currentText = normalizedText;
    codeEl.textContent = currentText;

    if (shouldStickToBottom) {
      requestAnimationFrame(() => {
        scrollToBottom();
      });
    }
  };

  const updateDisplayedTextFromRaw = () => {
    updateText(getDisplayText(rawText));
  };

  const refreshText = async (force = false) => {
    if (
      !options?.getText ||
      (!force && !autoRefreshEnabled) ||
      refreshInFlight
    ) {
      return;
    }

    if (body.isConnected) {
      hasEverBeenConnected = true;
    }
    if (!hasEverBeenConnected) {
      return;
    }
    if (
      typeof document !== 'undefined' &&
      document.body?.classList?.contains?.('modal-overlay-active')
    ) {
      seenOverlayActive = true;
    }
    if (!isModalElementActive(body, seenOverlayActive)) {
      destroyLiveRefresh();
      return;
    }

    refreshInFlight = true;
    const sessionId = refreshSessionId;

    try {
      const nextText = await options.getText({
        maskValues: options.maskText ? false : maskValuesEnabled,
      });

      if (!body.isConnected || (!force && !autoRefreshEnabled)) {
        return;
      }

      if (sessionId !== refreshSessionId) {
        return;
      }

      const normalizedText = nextText ?? '';
      rawText = normalizedText;
      updateText(getDisplayText(normalizedText));
    } catch (error) {
      console.warn('[renderModal] failed to refresh modal content', error);
    } finally {
      refreshInFlight = false;

      if (pendingRefresh) {
        const shouldForceRefresh = pendingForcedRefresh;
        pendingRefresh = false;
        pendingForcedRefresh = false;

        if ((shouldForceRefresh || autoRefreshEnabled) && body.isConnected) {
          void refreshText(shouldForceRefresh);
        }
      }
    }
  };

  const requestRefresh = () => {
    if (!options?.getText || !autoRefreshEnabled) {
      return;
    }

    if (refreshInFlight) {
      pendingRefresh = true;
      return;
    }

    void refreshText();
  };

  const requestForcedRefresh = () => {
    if (!options?.getText) {
      return;
    }

    if (refreshInFlight) {
      pendingRefresh = true;
      pendingForcedRefresh = true;
      return;
    }

    void refreshText(true);
  };

  const startRefreshTimer = () => {
    if (
      !options?.getText ||
      !autoRefreshEnabled ||
      timer ||
      typeof document === 'undefined'
    ) {
      return;
    }

    timer = setInterval(() => {
      requestRefresh();
    }, options.refreshMs ?? 3000);
  };

  const setAutoRefreshEnabled = (nextValue: boolean) => {
    autoRefreshEnabled = nextValue;
    refreshSessionId += 1;
    pendingRefresh = false;
    pendingForcedRefresh = false;

    if (autoRefreshInput) {
      autoRefreshInput.checked = nextValue;
    }

    if (nextValue) {
      startRefreshTimer();
      requestRefresh();
      return;
    }

    stopRefreshTimer();
  };

  const setMaskValuesEnabled = (nextValue: boolean) => {
    maskValuesEnabled = nextValue;
    refreshSessionId += 1;
    pendingRefresh = false;
    pendingForcedRefresh = false;

    if (maskValuesInput) {
      maskValuesInput.checked = nextValue;
    }

    if (options?.maskText) {
      updateDisplayedTextFromRaw();
      return;
    }

    requestForcedRefresh();
  };

  const footerChildren: HTMLElement[] = [
    ...(options?.extraButtons ?? []),
    renderButton({
      classNames: ['cbi-button-apply'],
      text: _('Download'),
      onClick: () => downloadAsTxt(currentText, name),
    }),
    renderButton({
      classNames: ['cbi-button-apply'],
      text: _('Copy'),
      onClick: () => copyToClipboard(`\`\`\`${name}\n${currentText}\n\`\`\``),
    }),
    renderButton({
      classNames: ['cbi-button-neutral'],
      text: _('Close'),
      onClick: () => {
        destroyLiveRefresh();
        ui.hideModal();
      },
    }),
  ];

  if (options?.getText && options?.showAutoRefreshToggle) {
    autoRefreshInput = document.createElement('input');
    autoRefreshInput.type = 'checkbox';
    autoRefreshInput.className = 'cbi-input-checkbox';
    autoRefreshInput.checked = autoRefreshEnabled;
    autoRefreshInput.addEventListener('change', () => {
      setAutoRefreshEnabled(autoRefreshInput!.checked);
    });

    footerChildren.unshift(
      E('label', { class: 'tachyon-partial-modal__checkbox' }, [
        autoRefreshInput,
        E(
          'span',
          { class: 'tachyon-partial-modal__checkbox-text' },
          options.autoRefreshLabel ?? _('Auto refresh'),
        ),
      ]) as HTMLElement,
    );
  }

  if (
    (options?.getText || options?.maskText) &&
    options?.showMaskValuesToggle
  ) {
    maskValuesInput = document.createElement('input');
    maskValuesInput.type = 'checkbox';
    maskValuesInput.className = 'cbi-input-checkbox';
    maskValuesInput.checked = maskValuesEnabled;
    maskValuesInput.addEventListener('change', () => {
      setMaskValuesEnabled(maskValuesInput!.checked);
    });

    footerChildren.unshift(
      E('label', { class: 'tachyon-partial-modal__checkbox' }, [
        maskValuesInput,
        E(
          'span',
          { class: 'tachyon-partial-modal__checkbox-text' },
          options.maskValuesLabel ?? _('Hide values'),
        ),
      ]) as HTMLElement,
    );
  }

  const body = E('div', { class: 'tachyon-partial-modal__body' }, [
    E('div', {}, [
      contentEl,

      E('div', { class: 'tachyon-partial-modal__footer' }, footerChildren),
    ]),
  ]) as HTMLElement;

  if (
    (options?.getText || options?.startAtEnd) &&
    typeof document !== 'undefined'
  ) {
    disposeLifecycle = registerModalCleanup(body, destroyLiveRefresh);

    observer = new MutationObserver(() => {
      if (body.isConnected) {
        hasEverBeenConnected = true;
      }
      if (
        hasEverBeenConnected &&
        document.body?.classList?.contains?.('modal-overlay-active')
      ) {
        seenOverlayActive = true;
      }
      if (
        hasEverBeenConnected &&
        !isModalElementActive(body, seenOverlayActive)
      ) {
        destroyLiveRefresh();
        return;
      }

      if (shouldScrollToBottomOnMount && body.isConnected) {
        scheduleInitialScrollToBottom();
        if (!options?.getText) {
          observer?.disconnect();
          observer = undefined;
        }
      }
    });

    if (options?.startAtEnd && document.body) {
      observer.observe(document.body, {
        childList: true,
        subtree: true,
      });
    } else {
      observer.observe(body, {
        childList: true,
        subtree: true,
      });
    }

    scheduleInitialScrollToBottom();
  }

  if (options?.getText && typeof document !== 'undefined') {
    if (!disposeLifecycle) {
      disposeLifecycle = registerModalCleanup(body, destroyLiveRefresh);
    }
    startRefreshTimer();
    requestRefresh();
  }

  updateDisplayedTextFromRaw();

  return body;
}
