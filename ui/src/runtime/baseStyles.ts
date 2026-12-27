const BASE_STYLE_ID = 'tachyon-runtime-base-styles';

const RUNTIME_BASE_CSS = `
*, *::before, *::after {
  box-sizing: border-box;
}

:root {
  --text-color-highest: var(--text, #f5f5f7);
  --on-primary-color: var(--accent-fg, #ffffff);
  --error-color-high: var(--danger, #ff453a);
  --error-color-medium: var(--danger, #ff453a);
  --error-color-low: var(--danger, #ff453a);
  --on-error-color: #ffffff;
  --success-color-high: var(--success, #30d158);
  --success-color-medium: var(--success, #30d158);
  --success-color-low: var(--success, #30d158);
  --on-success-color: #ffffff;
  --warn-color-high: var(--warn, #ff9f0a);
  --warn-color-medium: var(--warn, #ff9f0a);
  --warn-color-low: var(--warn, #ff9f0a);
  --on-warn-color: #111111;
  --disabled-opacity: 0.45;
}

.right {
  text-align: right;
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

.cbi-tabcontainer > [data-tab].cbi-tab-disabled,
.cbi-tabcontainer > [data-tab][data-tab-active="false"],
.cbi-tabcontainer.cbi-tab-disabled,
.cbi-tabcontainer[data-tab-active="false"] {
  display: none !important;
}

/* Exact OpenWrt LuCI DynamicList parity (cascade.css baseline for styles.ts) */
.cbi-dynlist {
  height: auto;
  min-height: 30px;
  display: inline-flex;
  flex-direction: column;
  width: 100%;
  box-sizing: border-box;
}

.cbi-dynlist > .item {
  position: relative;
  display: flex;
  align-items: center;
  min-height: 32px;
  margin-bottom: 4px;
  padding: 6px 2.35em 6px 10px;
  border: 1px solid var(--border-color-high, rgba(255, 255, 255, 0.15));
  border-radius: var(--r-xs, 6px);
  background: var(--background-color-high, #141416);
  color: var(--text-color-high, #f5f5f7);
  font-size: 13px;
  line-height: 1.35;
  overflow: hidden;
  word-break: break-all;
  cursor: pointer;
  user-select: text;
  box-sizing: border-box;
  transition: border-color 0.15s ease, background-color 0.15s ease;
}

.cbi-dynlist > .item:hover {
  border-color: var(--accent-ring, rgba(10, 132, 255, 0.36));
}

.cbi-dynlist > .item > span {
  flex: 1 1 auto;
  min-width: 0;
  pointer-events: none;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.cbi-dynlist > .item::after {
  content: "×";
  position: absolute;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  top: -1px;
  right: -1px;
  bottom: -1px;
  width: 2em;
  border: 1px solid var(--border-color-high, rgba(255, 255, 255, 0.15));
  border-radius: 0 var(--r-xs, 6px) var(--r-xs, 6px) 0;
  background: var(--background-color-low, #1c1c1f);
  font-weight: 700;
  font-size: 14px;
  color: var(--danger, #ff453a);
  pointer-events: auto;
  cursor: pointer;
  box-sizing: border-box;
  transition: border-color 0.15s ease, background-color 0.15s ease;
}

.cbi-dynlist > .item:hover::after {
  background: var(--danger-soft, rgba(255, 69, 58, 0.14));
  border-color: var(--danger-border, rgba(255, 69, 58, 0.36));
}

.cbi-dynlist.tachyon-dns-speed-list > .item {
  overflow: visible !important;
}

.cbi-dynlist > .add-item {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  box-sizing: border-box;
}

.cbi-dynlist > .add-item > input[type="text"] {
  flex: 1 1 auto;
  min-width: 0;
}

/* Prevent topbar history button badge from overlapping adjacent Search button when changes exist */
.tachyon-shell-layout[data-sidebar-pos="top"] .tachyon-history-btn--icon:has(.tachyon-history-btn__badge:not(.is-hidden)),
#cbi-tachyon[data-sidebar-pos="top"] .tachyon-history-btn--icon:has(.tachyon-history-btn__badge:not(.is-hidden)) {
  width: auto !important;
  min-width: 30px !important;
  padding: 0 7px !important;
  gap: 5px !important;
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
