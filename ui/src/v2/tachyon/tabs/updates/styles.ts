// @ts-nocheck
/* eslint-disable */
// language=CSS
import { TACHYON_UCI_PACKAGE as TACHYON_CBI_PREFIX } from '../../../constants';

export const styles = `
#cbi-${TACHYON_CBI_PREFIX}-updates-_mount_node {
    display: block;
    width: 100%;
    max-width: none;
}

#cbi-${TACHYON_CBI_PREFIX}-updates-_mount_node > .cbi-value-title {
    display: none;
}

#cbi-${TACHYON_CBI_PREFIX}-updates-_mount_node > .cbi-value-field,
#cbi-${TACHYON_CBI_PREFIX}-updates-_mount_node > .cbi-value-field > output,
#cbi-${TACHYON_CBI_PREFIX}-updates-_mount_node > .cbi-value-field > div,
#cbi-${TACHYON_CBI_PREFIX}-updates-_mount_node > output,
#cbi-${TACHYON_CBI_PREFIX}-updates-_mount_node > div {
    display: block;
    margin-left: 0;
    width: 100%;
    max-width: none;
    flex: 1 1 100%;
    box-sizing: border-box;
}

#cbi-${TACHYON_CBI_PREFIX}-updates > h3 {
    display: none;
}

.tachyon_updates-page {
    width: 100%;
    max-width: 100%;
    box-sizing: border-box;
}

.tachyon_updates-page__components {
    display: flex;
    flex-direction: column;
    gap: 12px;
    width: 100%;
}

.tachyon_updates-page__component {
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.22));
    border-radius: 12px;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    justify-content: flex-start;
    gap: 10px;
    min-width: 0;
    height: 100%;
    box-sizing: border-box;
    transition: border-color 0.15s ease;
}

.tachyon_updates-page__component__header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    border-bottom: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.14));
    padding-bottom: 10px;
    margin-bottom: 0;
    min-height: 28px;
}

.tachyon_updates-page__component__header-main {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    min-width: 0;
    flex: 1 1 auto;
}

.tachyon_updates-page__component__header-tools {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
    margin-left: auto;
}

.tachyon_updates-page__component__header-main .tachyon-badge {
    margin-left: 0 !important;
}

.tachyon_updates-page__component__title {
    color: var(--text-color-high);
    font-size: 14px;
    font-weight: 600;
    line-height: 1.25;
    white-space: nowrap;
}

.tachyon_updates-page__component__header-version {
    color: var(--text2, var(--text-color-medium));
    font-size: 12px;
    font-weight: 500;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 260px;
    padding: 2px 7px;
    border-radius: 6px;
    background: var(--hover);
    border: 1px solid var(--border);
    line-height: 1.35;
}

.tachyon_updates-page__component__repo-link {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    padding: 0;
    border: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.16));
    background: rgba(128, 128, 128, 0.06);
    border-radius: 6px;
    color: var(--text-color-medium, #888);
    text-decoration: none;
    cursor: pointer;
    transition: color 0.15s, background-color 0.15s, border-color 0.15s;
    flex-shrink: 0;
}

.tachyon_updates-page__component__repo-link:hover {
    color: var(--link-color, #3498db);
    background-color: var(--background-color-low, rgba(128, 128, 128, 0.14));
    border-color: var(--border-color-medium, rgba(128, 128, 128, 0.3));
}

.tachyon_updates-page__component__details {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    width: 100%;
}

.tachyon_updates-page__component__info-row {
    display: inline-flex;
    justify-content: flex-start;
    align-items: center;
    flex-wrap: wrap;
    min-height: 26px;
    gap: 6px;
    padding: 4px 10px;
    border-radius: 8px;
    background: rgba(148, 163, 184, 0.08);
    border: 1px solid rgba(148, 163, 184, 0.18);
    width: 100%;
    box-sizing: border-box;
}

.tachyon_updates-page__component__info-row--outdated {
    background: color-mix(in srgb, var(--tachyon-accent) 10%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 28%, transparent);
}

.tachyon_updates-page__component__info-row--latest {
    background: var(--success-soft);
    border-color: var(--success-border);
}

.tachyon_updates-page__component__info-label {
    color: var(--text-color-medium, #888);
    font-size: 12px;
    line-height: 1.3;
}

.tachyon_updates-page__component__info-value {
    color: var(--text-color-high, #000);
    font-weight: 600;
    font-size: 12px;
    text-align: left;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    overflow-wrap: anywhere;
}

.tachyon_updates-page__component__info-value--latest {
    flex-wrap: wrap;
    justify-content: flex-start;
}

.tachyon_updates-page__component__release-version-link {
    color: var(--link-color, #3498db) !important;
    text-decoration: underline;
    font-weight: 600;
}

.tachyon_updates-page__component__release-version-link:hover {
    color: var(--link-color-dark, #2980b9) !important;
}

.tachyon_updates-page__component__sha-info {
    font-family: var(--mono);
    font-size: 11px;
    color: var(--text2, var(--text-color-medium));
    background: var(--hover);
    border-radius: 4px;
    padding: 1px 6px;
    letter-spacing: 0.02em;
}

.tachyon_updates-page__component__actions {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: auto;
    padding-top: 2px;
}

.tachyon_updates-page__component__actions--with-details {
    border-top: 1px var(--background-color-low, lightgray) solid;
    padding-top: 10px;
}

.tachyon_updates-page__component__actions-main {
    display: flex;
    justify-content: flex-start;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
}

.tachyon_updates-page__component__actions-main > .btn,
.tachyon_updates-page__component__actions-main > .cbi-button,
.tachyon_updates-page__component__actions-main > .tachyon-partial-button {
    padding: 5px 11px !important;
    min-height: 32px !important;
    font-size: 12px !important;
    font-weight: 600 !important;
    border-radius: 8px !important;
    margin: 0 !important;
    white-space: nowrap !important;
}

.tachyon_updates-page__component__actions-main > select.cbi-input-select {
    height: auto !important;
    max-height: none !important;
    min-height: 32px !important;
    padding: 5px 30px 5px 10px !important;
    line-height: 1.35 !important;
    font-size: 12px !important;
    border-radius: 8px !important;
    margin: 0 !important;
    max-width: 100%;
}

.tachyon-update-modal__body {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 100%;
    box-sizing: border-box;
    padding: 6px 0;
}

.tachyon-update-modal__header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    border-bottom: 1px solid var(--border-color-low, rgba(128,128,128,0.2));
    padding-bottom: 10px;
}

.tachyon-update-modal__header-info {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
}

.tachyon-update-modal__component-name {
    font-size: 16px;
    font-weight: 600;
    color: var(--text-color-high, inherit);
}

.tachyon-update-modal__version-badge {
    font-size: 12px;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    padding: 2px 6px;
    border-radius: 5px;
    background: var(--hover);
    color: var(--text, inherit);
    border: 1px solid var(--border);
}

.tachyon-update-modal__timer-badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 13px;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    color: var(--text2);
}

.tachyon-update-modal__phase-badge {
    font-size: 12px;
    font-family: var(--mono);
    color: var(--accent);
    background: var(--accent-soft);
    border: 1px solid var(--accent-ring);
    padding: 2px 8px;
    border-radius: 5px;
    white-space: nowrap;
}

.tachyon-update-modal__phase-badge--hidden {
    display: none;
}

.tachyon-update-modal__success-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--color-green-base, #4cc38a);
    font-weight: 600;
}

.tachyon-update-modal__error-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--color-red-base, #e5484d);
    font-weight: 600;
}

.tachyon-update-modal__actions {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    margin-top: 6px;
    border-top: 1px solid var(--border-color-low, #dee2e6);
    padding-top: 10px;
    flex-wrap: wrap;
}

.tachyon-update-modal__action-buttons {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-left: auto;
}

.tachyon-update-modal__log-panel {
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: 1 1 auto;
    min-height: 0;
}

.tachyon-update-modal__log-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    color: var(--text-color-high, inherit);
}

.tachyon-update-modal__log-copy {
    padding: 2px 8px;
    font-size: 12px;
}

.tachyon-update-modal__log {
    margin: 0;
    height: 350px;
    min-height: 200px;
    overflow-y: auto;
    white-space: pre-wrap;
    word-break: break-all;
    font-family: var(--mono);
    font-size: 11px;
    line-height: 1.5;
    color: var(--text);
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 8px;
    flex: 1 1 auto;
    min-height: 0;
}

.tachyon-version-picker-modal-host {
    width: 100%;
    box-sizing: border-box;
}

.tachyon-version-picker {
    margin-top: 0;
    padding: 0;
    border: none;
    background: transparent;
}

.tachyon-version-picker__loading,
.tachyon-version-picker__error {
    padding: 6px 0;
    font-size: 12px;
    color: var(--text-color-medium, #6c757d);
}

.tachyon-version-picker__error {
    color: var(--color-red-base, #e74c3c);
}

.tachyon-version-picker__list {
    display: flex;
    flex-direction: column;
    gap: 6px;
}

.tachyon-version-picker__item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 0;
    border-bottom: 1px solid var(--border-color-low, #e9ecef);
}

.tachyon-version-picker__item:last-child {
    border-bottom: none;
}

.tachyon-version-picker__tag {
    font-weight: 600;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
    color: var(--text-color-high, inherit);
    white-space: nowrap;
}

.tachyon-version-picker__date {
    font-size: 11px;
    color: var(--text-color-medium, #6c757d);
    white-space: nowrap;
}

.tachyon-version-picker__prerelease {
    font-size: 10px;
    color: var(--color-yellow-base, #f39c12);
    border: 1px solid var(--color-yellow-base, #f39c12);
    border-radius: 3px;
    padding: 1px 4px;
    white-space: nowrap;
}

.tachyon-version-picker__actions {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-left: auto;
    flex-shrink: 0;
}

.tachyon-version-picker__channel-row {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--border-color-low, #dee2e6);
}

.tachyon-version-picker__channel-label {
    font-size: 12px;
    font-weight: 500;
    color: var(--text-color-medium, #6c757d);
    white-space: nowrap;
}

.tachyon-version-picker__channel-select {
    flex: 1 1 auto;
    min-width: 0;
    height: auto !important;
    max-height: none !important;
    min-height: 32px !important;
    padding: 5px 30px 5px 10px !important;
    line-height: 1.35 !important;
    font-size: 12px !important;
    border-radius: 6px !important;
    max-width: 100%;
}

.tachyon-version-picker__custom {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--border-color-low, #dee2e6);
}

.tachyon-version-picker__custom-input {
    flex: 1 1 auto;
    font-size: 12px;
    padding: 4px 8px;
    height: 30px;
}

.tachyon-version-picker__empty {
    padding: 6px 0;
    font-size: 12px;
    color: var(--text-color-medium, #6c757d);
    font-style: italic;
}

.tachyon-version-picker__pagination {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--border-color-low, #dee2e6);
}

.tachyon-version-picker__page-num {
    font-size: 12px;
    font-weight: 500;
    color: var(--text-color-medium, #6c757d);
}

@media (max-width: 640px) {
    .tachyon_updates-page__component__title {
        white-space: normal;
        overflow-wrap: anywhere;
    }
    .tachyon_updates-page__component__header-version {
        max-width: 100%;
    }
    .tachyon_updates-page__component__actions-main {
        flex-wrap: wrap;
    }
    .tachyon_updates-page__component__actions-main > .btn,
    .tachyon_updates-page__component__actions-main > .cbi-button,
    .tachyon_updates-page__component__actions-main > .tachyon-partial-button {
        white-space: normal !important;
        max-width: 100%;
    }
    .tachyon-version-picker__channel-row,
    .tachyon-version-picker__custom {
        flex-wrap: wrap;
    }
    .tachyon_updates-page__component__actions-main > select.cbi-input-select,
    .tachyon-version-picker__channel-select,
    .tachyon_updates-channel-select {
        min-height: 40px !important;
        height: auto !important;
        padding: 8px 36px 8px 12px !important;
        width: 100%;
        max-width: 100%;
    }
}

.tachyon_updates-panel {
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.22));
    border-radius: 12px;
    background: var(--surface, transparent);
    overflow: visible;
    box-sizing: border-box;
}

.tachyon_updates-panel__header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
    padding: 12px 16px;
    border-bottom: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.14));
}

.tachyon_updates-panel__header-left {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    min-width: 0;
}

.tachyon_updates-panel__title {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    line-height: 1.3;
    color: var(--text-color-high);
}

.tachyon_updates-panel__header-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-left: auto;
}

.tachyon_updates-channel-select {
    height: auto !important;
    max-height: none !important;
    min-height: 32px !important;
    padding: 5px 30px 5px 10px !important;
    line-height: 1.35 !important;
    font-size: 12px !important;
    font-weight: 500;
    border-radius: 8px !important;
    max-width: 100%;
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.28));
    background: var(--surface, transparent);
    color: var(--text-color-high);
}

.tachyon_updates-panel__btn,
.tachyon_updates-row__btn {
    padding: 5px 12px !important;
    min-height: 32px !important;
    font-size: 12px !important;
    font-weight: 600 !important;
    border-radius: 8px !important;
    margin: 0 !important;
    white-space: nowrap !important;
}

.tachyon_updates-summary-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 2px 9px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    border: 1px solid var(--border);
    background: var(--hover);
    color: var(--text2, var(--text-color-medium));
}

.tachyon_updates-summary-pill--ok {
    background: var(--success-soft);
    border-color: var(--success-border);
    color: var(--text-color-high);
}

.tachyon_updates-summary-pill--update {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 30%, transparent);
    color: var(--text-color-high);
}

.tachyon_updates-list {
    display: flex;
    flex-direction: column;
}

.tachyon_updates-row {
    display: grid;
    grid-template-columns: minmax(0, 1.45fr) minmax(140px, 1fr) auto;
    align-items: center;
    gap: 16px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.14));
}

.tachyon_updates-row:last-child {
    border-bottom: none;
}

.tachyon_updates-row__identity {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
}

.tachyon_updates-row__title-line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    min-width: 0;
}

.tachyon_updates-row__name {
    font-size: 14px;
    font-weight: 600;
    line-height: 1.25;
    color: var(--text-color-high);
    white-space: nowrap;
}

.tachyon_updates-row__version {
    font-family: var(--mono);
    font-size: 12px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    color: var(--text2, var(--text-color-medium));
    padding: 2px 7px;
    border-radius: 6px;
    background: var(--hover);
    border: 1px solid var(--border);
    line-height: 1.3;
    white-space: nowrap;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon_updates-row__subtitle {
    font-size: 12px;
    line-height: 1.35;
    color: var(--text2, var(--text-color-medium));
}

.tachyon_updates-row__status {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 7px;
    min-width: 0;
    font-size: 12px;
    line-height: 1.35;
}

.tachyon_updates-status-dot {
    width: 7px;
    height: 7px;
    border-radius: 999px;
    flex-shrink: 0;
    background: var(--text-color-medium, #888);
}

.tachyon_updates-status-dot--ok {
    background: var(--color-green-base, #4cc38a);
}

.tachyon_updates-status-dot--update {
    background: var(--tachyon-accent, #3b82f6);
}

.tachyon_updates-status-dot--warn {
    background: var(--color-yellow-base, #f59e0b);
}

.tachyon_updates-status-dot--neutral {
    background: var(--text-color-medium, #888);
    opacity: 0.7;
}

.tachyon_updates-row__status-text {
    color: var(--text-color-high);
    font-weight: 500;
}

.tachyon_updates-row__status-link {
    color: var(--accent-text, #409cff) !important;
    font-family: var(--mono);
    font-size: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    text-decoration: underline;
}

.tachyon_updates-row__actions {
    display: inline-flex;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
    flex-shrink: 0;
}

.tachyon_updates-menu-wrap {
    position: relative;
    display: inline-flex;
    align-items: center;
}

.tachyon_updates-menu-trigger {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.22));
    border-radius: 8px;
    background: transparent;
    color: var(--text-color-medium, #888);
    cursor: pointer;
    transition: background-color 0.15s ease, color 0.15s ease, border-color 0.15s ease;
}

.tachyon_updates-menu-trigger:hover,
.tachyon_updates-menu-trigger.is-open {
    color: var(--text-color-high);
    background: var(--hover);
    border-color: var(--border-color-medium, rgba(128, 128, 128, 0.34));
}

.tachyon_updates-menu-trigger:disabled {
    opacity: 0.5;
    cursor: default;
}

.tachyon_updates-menu {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    min-width: 200px;
    padding: 4px;
    border-radius: 10px;
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.28));
    background: var(--background-color-high, var(--bg, #18181b));
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.28);
    z-index: 40;
    display: flex;
    flex-direction: column;
    gap: 2px;
}

.tachyon_updates-menu__item {
    display: flex;
    align-items: center;
    width: 100%;
    padding: 7px 10px;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-color-high);
    font-size: 12px;
    font-weight: 500;
    text-align: left;
    text-decoration: none !important;
    cursor: pointer;
    box-sizing: border-box;
    white-space: nowrap;
}

.tachyon_updates-menu__item:hover:not(:disabled) {
    background: var(--hover);
    color: var(--text-color-high);
}

.tachyon_updates-menu__item:disabled {
    opacity: 0.45;
    cursor: default;
}

.tachyon_updates-menu__divider {
    height: 1px;
    margin: 3px 6px;
    background: var(--border-color-low, rgba(128, 128, 128, 0.16));
}

.tachyon_updates-edition-bar {
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.22));
    border-radius: 12px;
    padding: 12px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    box-sizing: border-box;
}

.tachyon-edition-bar__main {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
}

.tachyon-edition-bar__left {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
    min-width: 0;
    flex: 1 1 auto;
}

.tachyon-edition-bar__label {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-color-high);
    white-space: nowrap;
}

.tachyon-edition-bar__desc {
    font-size: 12px;
    line-height: 1.4;
    color: var(--text2, var(--text-color-medium));
}

.tachyon_updates-edition-bar .tachyon-mode-switcher__btn:disabled {
    opacity: 0.55;
    cursor: default;
}

.tachyon-edition-badge {
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    padding: 2px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--hover);
    color: var(--text);
}

.tachyon-edition-badge--light {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 32%, transparent);
}

.tachyon-edition-badge--warn {
    background: rgba(245, 158, 11, 0.1);
    border-color: rgba(245, 158, 11, 0.36);
}

.tachyon-edition-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    padding: 8px 12px;
    border-radius: 8px;
    font-size: 12px;
    line-height: 1.45;
    border: 1px solid var(--border);
    background: var(--hover);
    color: var(--text);
}

.tachyon-edition-banner--warn {
    border-color: rgba(245, 158, 11, 0.35);
    background: rgba(245, 158, 11, 0.08);
}

.tachyon-edition-banner--info {
    border-color: rgba(148, 163, 184, 0.28);
    background: rgba(148, 163, 184, 0.08);
}

.tachyon-edition-banner__text {
    flex: 1 1 260px;
    min-width: 0;
}

.tachyon-edition-bar__checkbox-label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--text);
    cursor: pointer;
    user-select: none;
}

.tachyon-edition-confirm-warnings {
    margin: 0;
    padding-left: 18px;
    font-size: 12px;
    line-height: 1.5;
    color: var(--text2, var(--text-color-medium));
}

.tachyon_updates-safe-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 12px;
    padding: 12px 16px;
    margin: 0;
    border-bottom: 1px solid rgba(245, 158, 11, 0.28);
    border-radius: 12px 12px 0 0;
    background: rgba(245, 158, 11, 0.08);
    color: var(--text-color-high);
    box-sizing: border-box;
}

.tachyon_updates-safe-banner__info {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    flex: 1 1 240px;
}

.tachyon_updates-safe-banner__info strong {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-color-high);
}

.tachyon_updates-safe-banner__meta {
    font-size: 12px;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    color: var(--text2, var(--text-color-medium));
    overflow-wrap: anywhere;
}

.tachyon_updates-safe-banner__actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    flex-shrink: 0;
}

.tachyon_updates-safe-settings {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 16px;
    box-sizing: border-box;
}

.tachyon_updates-safe-settings__row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 16px;
}

.tachyon_updates-safe-settings__row label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    margin: 0;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--text-color-high);
    cursor: pointer;
}

.tachyon_updates-safe-settings__row input[type="checkbox"] {
    margin: 0;
    flex-shrink: 0;
}

.tachyon_updates-safe-settings__row select.cbi-input-select {
    height: auto !important;
    max-height: none !important;
    min-height: 30px !important;
    padding: 4px 28px 4px 10px !important;
    font-size: 12px !important;
    border-radius: 8px !important;
}

.tachyon_updates-safe-settings__warn {
    padding: 8px 12px;
    border-radius: 8px;
    font-size: 12px;
    line-height: 1.45;
    border: 1px solid rgba(245, 158, 11, 0.35);
    background: rgba(245, 158, 11, 0.08);
    color: var(--text-color-high);
    overflow-wrap: anywhere;
}

@media (max-width: 720px) {
    .tachyon_updates-row {
        grid-template-columns: 1fr;
        gap: 10px;
    }

    .tachyon_updates-row__actions {
        justify-content: flex-start;
        flex-wrap: wrap;
    }

    .tachyon_updates-menu {
        left: 0;
        right: auto;
        min-width: 180px;
        max-width: calc(100vw - 32px);
    }

    .tachyon_updates-menu__item {
        white-space: normal;
    }
}
`;
