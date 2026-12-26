const BASE_STYLE_ID = 'tachyon-runtime-base-styles';

const RUNTIME_BASE_CSS = `
*, *::before, *::after {
  box-sizing: border-box;
}

#modal_overlay {
  position: fixed;
  inset: 0;
  z-index: 9000;
  display: none;
  align-items: flex-start;
  justify-content: center;
  overflow-y: auto;
  padding: 36px 16px;
  background: var(--modal-backdrop, rgba(0, 0, 0, 0.62));
  backdrop-filter: blur(4px);
  -webkit-backdrop-filter: blur(4px);
}

body.modal-overlay-active {
  overflow: hidden;
}

body.modal-overlay-active #modal_overlay {
  display: flex;
}

#modal_overlay > .modal {
  position: relative;
  margin: auto;
  max-width: 900px;
  width: 100%;
  box-sizing: border-box;
  z-index: 9001;
}

#modal_overlay > .modal .right.button-row,
#modal_overlay > .modal .button-row {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  gap: 8px;
  margin-top: 16px;
  padding-top: 12px;
  border-top: 1px solid var(--border, rgba(255, 255, 255, 0.08));
}

.cbi-value.hidden,
[data-depends-hidden="true"] {
  display: none !important;
}

.cbi-tabcontainer.cbi-tab-disabled,
.cbi-tabcontainer[data-tab-active="false"] {
  display: none !important;
}
`;

export function injectRuntimeBaseStyles(): void {
  if (typeof document === 'undefined') return;
  if (document.getElementById(BASE_STYLE_ID)) return;
  const style = document.createElement('style');
  style.id = BASE_STYLE_ID;
  style.textContent = RUNTIME_BASE_CSS;
  document.head.appendChild(style);
}
