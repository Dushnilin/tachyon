// @ts-nocheck
/* eslint-disable */
// language=CSS
import { TACHYON_UCI_PACKAGE as TACHYON_CBI_PREFIX } from '../../../constants';

export const styles = `
#cbi-${TACHYON_CBI_PREFIX}-dashboard-_mount_node {
    display: block;
    width: 100%;
    max-width: none;
}

#cbi-${TACHYON_CBI_PREFIX}-dashboard-_mount_node > .cbi-value-title {
    display: none;
}

#cbi-${TACHYON_CBI_PREFIX}-dashboard-_mount_node > .cbi-value-field,
#cbi-${TACHYON_CBI_PREFIX}-dashboard-_mount_node > .cbi-value-field > output,
#cbi-${TACHYON_CBI_PREFIX}-dashboard-_mount_node > .cbi-value-field > div,
#cbi-${TACHYON_CBI_PREFIX}-dashboard-_mount_node > div,
#cbi-${TACHYON_CBI_PREFIX}-dashboard-_mount_node > output {
    display: block;
    margin-left: 0;
    width: 100%;
    max-width: none;
    flex: 1 1 100%;
    box-sizing: border-box;
}

#cbi-${TACHYON_CBI_PREFIX}-dashboard > h3 {
    display: none;
}

.tachyon_dashboard-page {
    display: block;
    width: 100%;
    box-sizing: border-box;
    --dashboard-grid-columns: 4;
    --dashboard-grid-min-width: 180px;
}

.tachyon-section-inspector-modal {
    --dashboard-grid-columns: 2;
    --dashboard-grid-min-width: 240px;
}

@media (max-width: 640px) {
    .tachyon-section-inspector-modal {
        --dashboard-grid-columns: 1;
        --dashboard-grid-min-width: 180px;
    }
}

.tachyon_dashboard-page__service-stopped {
    display: none;
    width: 100%;
    min-height: 140px;
    margin-top: 12px;
    align-items: center;
    justify-content: center;
    padding: 20px;
    box-sizing: border-box;
    border: 1px dashed var(--border-color-high, #555);
    border-radius: 6px;
    color: var(--text-color-medium, #888);
    background: transparent;
    font-family: inherit;
    font-size: inherit;
    font-weight: inherit;
    line-height: inherit;
    font-style: italic;
    text-align: center;
}

.tachyon_dashboard-page--service-stopped .tachyon_dashboard-page__service-stopped {
    display: flex;
}

.tachyon_dashboard-page--service-stopped #dashboard-widgets-sections-list,
.tachyon_dashboard-page--service-stopped #dashboard-connections-grid,
.tachyon_dashboard-page--service-stopped #dashboard-sections-grid {
    display: none !important;
}

@media (max-width: 900px) {
    .tachyon_dashboard-page {
        --dashboard-grid-columns: 2;
    }
}

@media (max-width: 560px) {
    .tachyon_dashboard-page {
        --dashboard-grid-columns: 1;
        --dashboard-grid-min-width: 0;
    }
}

.tachyon_dashboard-page__widgets-section {
    margin-top: 10px;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 420px), 1fr));
    grid-gap: 12px;
}

#dashboard-widget-system-services {
    min-width: 0;
}

.tachyon-dual-card {
    min-height: 140px;
    height: 100%;
    display: flex;
    flex-direction: column;
    box-sizing: border-box;
}

.tachyon-dual-card--system-pinned {
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 28%, transparent) !important;
    box-shadow: none;
    background: var(--background-color-high, rgba(128, 128, 128, 0.04));
}

.tachyon-dual-card__header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
    padding-bottom: 5px;
    border-bottom: 1px solid rgba(128, 128, 128, 0.15);
}

.tachyon-dual-card__title-text {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-color-high, inherit);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon-dual-card__badge {
    display: inline-flex;
    align-items: center;
    padding: 1px 7px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    color: var(--tachyon-accent-text);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 26%, transparent);
    flex-shrink: 0;
}

.tachyon-dual-card__badge--neutral {
    background: rgba(120, 120, 120, 0.12);
    color: var(--text-color-medium, #94a3b8);
    border: 1px solid rgba(120, 120, 120, 0.25);
}

.tachyon-dual-card__body {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 14px;
    align-items: stretch;
    flex: 1 1 auto;
    min-width: 0;
}

.tachyon-dual-card__col {
    min-width: 0;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
}

.tachyon-dual-card__col:first-child {
    padding-right: 12px;
    border-right: 1px solid rgba(128, 128, 128, 0.12);
}

.tachyon-dual-card__column-title {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.01em;
    color: var(--text-color-medium, #94a3b8);
    margin-bottom: 5px;
    padding-bottom: 3px;
    border-bottom: 1px dashed rgba(128, 128, 128, 0.2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

@media (max-width: 768px) {
    .tachyon-dual-card__body {
        grid-template-columns: 1fr;
        gap: 12px;
    }
    .tachyon-dual-card__col:first-child {
        padding-right: 0;
        border-right: none;
        padding-bottom: 10px;
        border-bottom: 1px solid rgba(128, 128, 128, 0.12);
    }
}

.tachyon_dashboard-page__widgets-section__item {
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.22));
    border-radius: 12px;
    padding: 14px 16px;
    min-width: 0;
    background: var(--background-color-high, rgba(128, 128, 128, 0.04));
    display: flex;
    flex-direction: column;
}

.tachyon_dashboard-page__widgets-section__item__title {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-color-high, inherit);
    margin-bottom: 6px;
    display: block;
    border-bottom: 1px solid rgba(128, 128, 128, 0.15);
    padding-bottom: 4px;
}

.tachyon_dashboard-page__widgets-section__item__row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    line-height: 1.5;
    min-height: 24px;
    margin-top: 3px;
    min-width: 0;
}

.tachyon_dashboard-page__widgets-section__item__row--success .tachyon_dashboard-page__widgets-section__item__row__value {
    color: var(--success-color-medium, green);
}

.tachyon_dashboard-page__widgets-section__item__row--error .tachyon_dashboard-page__widgets-section__item__row__value {
    color: var(--error-color-medium, red);
}

.tachyon_dashboard-page__widgets-section__item__row__key {
    white-space: nowrap;
    flex-shrink: 0;
    font-weight: 500;
    opacity: 0.85;
}

.tachyon_dashboard-page__widgets-section__item__row__value {
    text-align: right;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
    font-weight: 600;
}

.tachyon-stat--down {
    color: var(--text-color-high, #e2e8f0) !important;
    font-weight: 600;
}

.tachyon-stat--up {
    color: var(--text-color-medium, #94a3b8) !important;
    font-weight: 600;
}

.tachyon-stat--session {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
}

.tachyon-stat--separator {
    opacity: 0.45;
    font-size: 10px;
    padding: 0 1px;
}

.tachyon-stat--bold {
    font-weight: 600;
    color: var(--text-color-high, inherit);
}

.tachyon_dashboard-page__top-domains-container {
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px solid rgba(128, 128, 128, 0.15);
}

.tachyon_dashboard-page__top-domains-header {
    font-size: 12px;
    font-weight: 600;
    opacity: 0.75;
    margin-bottom: 6px;
}

.tachyon_dashboard-page__top-domains-list {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 290px), 1fr));
    gap: 8px;
}

.tachyon_dashboard-page__top-domain-chip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    background: rgba(148, 163, 184, 0.06);
    border: 1px solid rgba(148, 163, 184, 0.18);
    border-radius: 6px;
    padding: 4px 10px;
    font-size: 12px;
    color: var(--text-color-high);
    box-sizing: border-box;
    min-width: 0;
}

.tachyon_dashboard-page__top-domain-chip__icon {
    display: inline-flex;
    align-items: center;
    font-size: 11px;
    opacity: 0.85;
    flex-shrink: 0;
}

.tachyon_dashboard-page__top-domain-chip b {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

.tachyon_dashboard-page__top-domain-chip__badge {
    font-size: 11px;
    font-weight: 600;
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent);
    padding: 1px 6px;
    border-radius: 4px;
    flex-shrink: 0;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon_dashboard-page__outbound-section {
    margin-top: 10px;
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.22));
    background: var(--background-color-high, rgba(128, 128, 128, 0.04));
    border-radius: 12px;
    padding: 13px 16px;
    width: 100%;
    box-sizing: border-box;
    transition: border-color 0.14s ease, background-color 0.14s ease;
}

.tachyon_dashboard-page__outbound-section:hover {
    border-color: color-mix(in srgb, var(--tachyon-accent) 35%, transparent);
}

.tachyon_dashboard-page__service-sections-row {
    margin-top: 10px;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 280px), 1fr));
    gap: 10px;
    width: 100%;
    box-sizing: border-box;
}

.tachyon_dashboard-page__service-sections-row > .tachyon_dashboard-page__outbound-section {
    margin-top: 0;
}

/* The runtime quarantined this section: tachyon-core refused the config it
   produced, so the section is not loaded while everything else runs. */
.tachyon_dashboard-page__outbound-section--error {
    border-color: var(--error-color-medium, red);
}

.tachyon_dashboard-page__outbound-section__config-error-badge {
    flex-shrink: 0;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--error-color-medium, #e5484d);
    color: #fff;
    font-size: 11px;
    font-weight: 600;
    cursor: help;
}

.tachyon_dashboard-page__outbound-section__title-section {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px 12px;
    min-width: 0;
    padding: 8px 12px;
    margin-bottom: 8px;
    border-radius: 10px;
    background: rgba(120, 120, 120, 0.05);
    border: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.16));
}

.tachyon_dashboard-page__outbound-section__title-section__title {
    color: var(--text-color-high);
    font-weight: 600;
    min-width: 0;
    overflow-wrap: anywhere;
}

.tachyon-section-inspector-modal .tachyon_dashboard-page__outbound-section__title-section__title {
    display: none !important;
}

.tachyon-section-row__metrics {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 8px;
    min-width: 0;
}

.tachyon-section-row__selector {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 2px 10px;
    border-radius: 7px;
    font-size: 11.5px;
    font-weight: 600;
    line-height: 1.2;
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 28%, transparent);
    box-sizing: border-box;
    white-space: nowrap;
    margin: 0;
}

.tachyon-section-row__selector--interactive {
    cursor: pointer;
    transition: background 0.15s ease, border-color 0.15s ease, transform 0.1s ease;
}

.tachyon-section-row__selector--interactive:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 20%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent);
}

.tachyon-section-row__selector svg {
    width: 13px;
    height: 13px;
    flex-shrink: 0;
    opacity: 0.85;
}

.tachyon-section-row__selector-dot {
    font-size: 11px;
    line-height: 1;
}

.tachyon-section-row__traffic {
    display: inline-flex;
    align-items: center;
    gap: 5px;
}

.tachyon-traffic-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 22px;
    padding: 1px 7px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    box-sizing: border-box;
}

.tachyon-traffic-pill--down {
    color: var(--text-color-high, #e2e8f0);
    background: rgba(148, 163, 184, 0.08);
    border: 1px solid rgba(148, 163, 184, 0.2);
}

.tachyon-traffic-pill--up {
    color: var(--text-color-medium, #94a3b8);
    background: rgba(148, 163, 184, 0.05);
    border: 1px solid rgba(148, 163, 184, 0.16);
}

.tachyon_dashboard-page__outbound-section__title-section__actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    flex: 0 1 auto;
    flex-wrap: wrap;
    margin-left: auto;
}

.tachyon_dashboard-page .btn.tachyon_dashboard-page__outbound-section__subscription-update,
.tachyon-section-inspector-modal .btn.tachyon_dashboard-page__outbound-section__subscription-update {
    min-width: 0;
    width: auto;
    min-height: 28px;
    height: 28px;
    padding: 3px 11px;
    font-size: 12px;
    border-radius: 7px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    margin: 0;
}

.tachyon_dashboard-page__outbound-section__subscription-update svg {
    width: 15px;
    height: 15px;
    display: block;
    flex: 0 0 auto;
}

.tachyon_dashboard-page__outbound-section__subscription-update[disabled] {
    cursor: not-allowed;
    opacity: 0.65;
}

.tachyon_dashboard-page .btn.dashboard-sections-grid-item-test-latency,
.tachyon-section-inspector-modal .btn.dashboard-sections-grid-item-test-latency {
    min-width: 0;
    width: auto;
    min-height: 28px;
    height: 28px;
    padding: 3px 11px;
    font-size: 12px;
    border-radius: 7px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    margin: 0;
}

.tachyon_dashboard-page .btn.dashboard-sections-grid-item-test-latency svg,
.tachyon-section-inspector-modal .btn.dashboard-sections-grid-item-test-latency svg {
    width: 15px;
    height: 15px;
    display: block;
    flex: 0 0 auto;
}

.tachyon_dashboard-page .btn.dashboard-sections-grid-item-test-latency[disabled],
.tachyon-section-inspector-modal .btn.dashboard-sections-grid-item-test-latency[disabled] {
    cursor: not-allowed;
    opacity: 0.65;
}

.tachyon_dashboard-page__sections-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 16px;
    margin-bottom: 4px;
    padding: 0 2px;
    gap: 12px;
    min-width: 0;
}

.tachyon_dashboard-page__sections-header__title {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-color-high);
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.01em;
    min-width: 0;
    overflow-wrap: anywhere;
}

.tachyon_dashboard-page__sections-header__title svg {
    flex-shrink: 0;
    opacity: 0.85;
}

.tachyon_dashboard-page__sections-header__actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 6px;
    flex-shrink: 0;
}

.tachyon_dashboard-page .btn#dashboard-test-all-sections-button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    white-space: nowrap;
    vertical-align: middle;
    padding: 4px 14px;
    height: 30px;
    min-height: 28px;
    font-size: 13px;
}

#dashboard-test-all-sections-button svg {
    width: 15px;
    height: 15px;
    display: block;
    flex: 0 0 15px;
}

#dashboard-test-all-sections-button[disabled] {
    cursor: not-allowed;
    opacity: 0.65;
}

@media (max-width: 480px) {
    .tachyon_dashboard-page__sections-header {
        flex-wrap: wrap;
        gap: 8px;
    }
}

.tachyon_dashboard-page__outbound-grid {
    margin-top: 5px;
    display: grid;
    grid-template-columns: repeat(var(--dashboard-grid-columns, 2), minmax(0, 1fr));
    grid-gap: 10px;
}

.tachyon_dashboard-page__subscription-meta {
    --subscription-meta-action-size: 26px;
    --subscription-meta-action-gap: 6px;
    grid-column: 1 / -1;
    border: 1px solid var(--border-color-low, rgba(148, 163, 184, 0.2));
    border-radius: 8px;
    padding: 8px 12px;
    background: var(--tachyon-bg-card-elevated, var(--background-color-high, rgba(148, 163, 184, 0.04)));
    box-sizing: border-box;
    min-width: 0;
}

.tachyon_dashboard-page__subscription-meta--collapsible {
    cursor: pointer;
    user-select: none;
    transition: border-color 0.18s cubic-bezier(0.22, 1, 0.36, 1), background-color 0.18s cubic-bezier(0.22, 1, 0.36, 1);
}

.tachyon_dashboard-page__subscription-meta--collapsible:hover {
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent);
}

.tachyon_dashboard-page__source-group--manual {
    border-style: dashed;
    background: var(--background-color-high, rgba(128, 128, 128, 0.03));
}

.tachyon_dashboard-page__source-group__count {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 1px 7px;
    border-radius: 5px;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    background: color-mix(in srgb, var(--tachyon-accent) 16%, transparent);
    color: var(--tachyon-accent-text);
    flex-shrink: 0;
}

.tachyon_dashboard-page__source-group__active-badge {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 8px;
    border-radius: 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 30%, transparent);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: min(380px, 50vw);
}

.tachyon_dashboard-page__subscription-meta__main {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    width: 100%;
}

.tachyon_dashboard-page__source-group--manual .tachyon_dashboard-page__subscription-meta__main {
    flex-direction: row;
    flex-wrap: wrap;
    align-items: center;
}

.tachyon_dashboard-page__subscription-meta__header-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 6px 10px;
    min-width: 0;
    width: 100%;
}

.tachyon_dashboard-page__subscription-meta__title-group {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 8px;
    min-width: 0;
    flex: 0 1 auto;
    margin-right: auto;
}

.tachyon_dashboard-page__subscription-meta__heading {
    flex: 0 0 auto;
    color: var(--text-color-medium, #94a3b8);
    font-size: 12px;
    font-weight: 600;
    line-height: 1.25;
    white-space: nowrap;
}

.tachyon_dashboard-page__source-group--manual .tachyon_dashboard-page__subscription-meta__heading {
    color: var(--text-color-high);
    font-size: 13px;
    font-weight: 600;
    text-transform: none;
    letter-spacing: normal;
}

.tachyon_dashboard-page__subscription-meta__title {
    flex: 0 1 auto;
    min-width: 0;
    color: var(--text-color-high);
    font-size: 13.5px;
    font-weight: 600;
    line-height: 1.3;
    word-break: normal;
    overflow-wrap: break-word;
}

.tachyon_dashboard-page__subscription-meta__facts {
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    flex: 0 1 auto;
}

.tachyon_dashboard-page__subscription-meta__fact {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 9px;
    border-radius: 6px;
    background: var(--background-color-low, rgba(148, 163, 184, 0.06));
    border: 1px solid var(--border-color-low, rgba(148, 163, 184, 0.16));
    box-sizing: border-box;
    line-height: 1;
    white-space: nowrap;
    flex: 0 0 auto;
}

.tachyon_dashboard-page__subscription-meta__fact--traffic {
    min-width: 0;
    flex: 0 0 auto;
    max-width: none;
}

.tachyon_dashboard-page__subscription-meta__fact-top {
    display: inline-flex;
    align-items: baseline;
    gap: 5px;
    min-width: 0;
}

.tachyon_dashboard-page__subscription-meta__fact-key {
    color: var(--text-color-medium);
    font-size: 11px;
    font-weight: 500;
    white-space: nowrap;
}

.tachyon_dashboard-page__subscription-meta__fact-value {
    color: var(--text-color-high);
    font-size: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
}

.tachyon_dashboard-page__subscription-meta__progress {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--tachyon-accent) 18%, transparent);
    overflow: hidden;
    flex-shrink: 0;
}

.tachyon_dashboard-page__subscription-meta__progress-bar {
    height: 100%;
    border-radius: 999px;
    background: var(--tachyon-accent, #7c86ff);
    transition: width 0.25s cubic-bezier(0.22, 1, 0.36, 1);
}

.tachyon_dashboard-page__subscription-meta__actions {
    flex: 0 0 auto;
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--subscription-meta-action-gap);
}

.tachyon_dashboard-page .btn.tachyon_dashboard-page__subscription-meta__action,
.tachyon-section-inspector-modal .btn.tachyon_dashboard-page__subscription-meta__action {
    width: auto;
    height: var(--subscription-meta-action-size);
    min-width: var(--subscription-meta-action-size);
    min-height: var(--subscription-meta-action-size);
    padding: 3px 10px;
    border-radius: 7px;
    font-size: 11.5px;
    font-weight: 600;
    gap: 5px;
    box-sizing: border-box;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: 0 0 auto;
    line-height: 1;
    margin: 0;
    text-decoration: none;
}

.tachyon_dashboard-page__subscription-meta__action svg {
    width: 14px;
    height: 14px;
    display: block;
    flex: 0 0 auto;
}

.tachyon_dashboard-page__subscription-meta__action-label {
    white-space: nowrap;
}

.tachyon_dashboard-page__subscription-meta__announce {
    margin: 8px 0 0;
    border-left: 3px solid var(--tachyon-accent);
    border-radius: 0 6px 6px 0;
    padding: 5px 10px;
    background: var(--background-color-low, rgba(0, 0, 0, 0.04));
    color: var(--text-color-medium);
    font-size: 12px;
    font-style: italic;
    line-height: 1.35;
    overflow-wrap: anywhere;
}

@media (max-width: 700px) {
    .tachyon_dashboard-page__subscription-meta__header-row {
        align-items: flex-start;
    }

    .tachyon_dashboard-page__subscription-meta__actions {
        margin-left: 0;
    }
}

.tachyon_dashboard-page__outbound-grid__item {
    border: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.22));
    border-radius: 10px;
    padding: 10px 12px;
    background: var(--background-color-high, rgba(128, 128, 128, 0.025));
    transition: border-color 0.16s ease, box-shadow 0.16s ease, background 0.16s ease;
    min-width: 0;
    position: relative;
}

.tachyon_dashboard-page__outbound-grid__item--selectable {
    cursor: pointer;
}

.tachyon_dashboard-page__outbound-grid__item--selectable:hover {
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent);
}

.tachyon_dashboard-page__outbound-grid__item--active {
    border-color: var(--tachyon-accent) !important;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--tachyon-accent) 35%, transparent) !important;
}

.tachyon_dashboard-page__outbound-grid__item--active:hover {
    border-color: var(--tachyon-accent-text) !important;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--tachyon-accent) 48%, transparent) !important;
}

.tachyon_dashboard-page__outbound-grid__item--disabled {
    cursor: default;
}

.tachyon_dashboard-page__outbound-grid__item--switching {
    border-color: transparent !important;
    overflow: hidden;
    cursor: wait;
}

.tachyon_dashboard-page__outbound-grid__item__snake {
    position: absolute;
    top: 0;
    left: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
    z-index: 9999;
    box-sizing: border-box;
}

.tachyon_dashboard-page__outbound-grid__item__snake rect {
    stroke: var(--tachyon-accent);
    stroke-width: 4;
    animation: tachyon-dashboard-selector-snake-svg 1.2s linear infinite;
}

@keyframes tachyon-dashboard-selector-snake-svg {
    0% {
        stroke-dasharray: 30 70;
        stroke-dashoffset: 100;
    }
    100% {
        stroke-dasharray: 30 70;
        stroke-dashoffset: 0;
    }
}

.tachyon_dashboard-page__outbound-grid__item__header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 8px;
    min-width: 0;
}

.tachyon_dashboard-page__outbound-grid__item__title-wrapper {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex: 1 1 auto;
}

.tachyon_dashboard-page__outbound-grid__item__header b {
    min-width: 0;
    line-height: 1.25;
    overflow-wrap: anywhere;
}

.tachyon_dashboard-page__outbound-grid__item__prefix-badge {
    display: inline-flex;
    align-items: center;
    font-size: 11px;
    font-weight: 500;
    line-height: 1.3;
    padding: 1px 6px;
    border-radius: 4px;
    background: rgba(128, 128, 128, 0.2);
    color: var(--text-color-medium, #999);
    max-width: 100%;
    overflow-wrap: anywhere;
    word-break: break-word;
}

.tachyon_dashboard-page__outbound-grid__item__selected-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1;
    padding: 2px 7px;
    border-radius: 5px;
    background: color-mix(in srgb, var(--tachyon-accent) 16%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 38%, transparent);
    color: var(--tachyon-accent-text);
    letter-spacing: 0.01em;
    white-space: nowrap;
}

.tachyon_dashboard-page__outbound-grid__item__hidden-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: 10.5px;
    font-weight: 600;
    line-height: 1;
    padding: 2px 6px;
    border-radius: 5px;
    background: rgba(148, 163, 184, 0.16);
    border: 1px dashed rgba(148, 163, 184, 0.45);
    color: var(--text3);
    letter-spacing: 0.01em;
    white-space: nowrap;
}

.tachyon_dashboard-page__outbound-grid__item--hidden,
.tachyon-dashboard-nodes-table__row.is-dashboard-hidden {
    opacity: 0.72;
}

.tachyon_proto-popover-trigger {
    position: relative;
    cursor: help;
}

.tachyon_proto-popover {
    display: none;
    position: absolute;
    left: 0;
    bottom: calc(100% + 6px);
    z-index: 10050;
    min-width: 220px;
    max-width: 310px;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--background-color-high, #ffffff);
    color: var(--text-color-high, #1e293b);
    border: 1px solid var(--border-color-medium, rgba(128, 128, 128, 0.25));
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.16);
    font-size: 11.5px;
    line-height: 1.4;
    text-align: left;
    pointer-events: none;
    white-space: normal;
}

.tachyon_proto-popover-trigger:hover .tachyon_proto-popover {
    display: block;
}

.tachyon_proto-popover--mac {
    min-width: min(340px, calc(100vw - 32px));
    max-width: min(440px, calc(100vw - 24px));
    width: max-content;
}

.tachyon_proto-popover--mac .tachyon_proto-popover__header {
    font-family: var(--mono);
    font-size: 12.5px;
    letter-spacing: 0.3px;
}

.tachyon_proto-popover--mac .tachyon_proto-popover__val {
    word-break: normal;
    white-space: nowrap;
    font-family: inherit;
    font-size: 11.5px;
}

.tachyon_proto-popover__header {
    font-weight: 600;
    font-size: 12px;
    color: var(--tachyon-accent);
    border-bottom: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.18));
    padding-bottom: 4px;
    margin-bottom: 5px;
    word-break: break-word;
}

.tachyon_proto-popover__row {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 10px;
    padding: 1.5px 0;
}

.tachyon_proto-popover__label {
    color: var(--text-color-medium, #64748b);
    font-weight: 500;
    flex: 0 0 auto;
}

.tachyon_proto-popover__val {
    color: var(--text-color-high, #0f172a);
    font-family: var(--mono);
    font-weight: 600;
    text-align: right;
    word-break: break-all;
}

.tachyon_proto-popover__desc {
    margin-top: 6px;
    padding-top: 5px;
    border-top: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.18));
    font-size: 11px;
    line-height: 1.35;
    color: var(--text-color-medium, #64748b);
}

[data-darkmode="true"] .tachyon_proto-popover,
[data-theme="dark"] .tachyon_proto-popover,
.dark .tachyon_proto-popover,
body.dark-theme .tachyon_proto-popover {
    background: var(--background-color-high, rgba(20, 24, 33, 0.97));
    color: var(--text-color-high, #f1f5f9);
    border-color: var(--border-color-medium, rgba(255, 255, 255, 0.16));
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
}

[data-darkmode="true"] .tachyon_proto-popover__header,
[data-theme="dark"] .tachyon_proto-popover__header,
.dark .tachyon_proto-popover__header,
body.dark-theme .tachyon_proto-popover__header {
    color: var(--tachyon-accent-text);
    border-bottom-color: var(--border-color-low, rgba(255, 255, 255, 0.12));
}

[data-darkmode="true"] .tachyon_proto-popover__label,
[data-theme="dark"] .tachyon_proto-popover__label,
.dark .tachyon_proto-popover__label,
body.dark-theme .tachyon_proto-popover__label {
    color: var(--text-color-medium, #94a3b8);
}

[data-darkmode="true"] .tachyon_proto-popover__val,
[data-theme="dark"] .tachyon_proto-popover__val,
.dark .tachyon_proto-popover__val,
body.dark-theme .tachyon_proto-popover__val {
    color: var(--text-color-high, #f8fafc);
}

[data-darkmode="true"] .tachyon_proto-popover__desc,
[data-theme="dark"] .tachyon_proto-popover__desc,
.dark .tachyon_proto-popover__desc,
body.dark-theme .tachyon_proto-popover__desc {
    color: var(--text-color-medium, #94a3b8);
    border-top-color: var(--border-color-low, rgba(255, 255, 255, 0.12));
}

@media (prefers-color-scheme: dark) {
    :root:not([data-darkmode="false"]):not([data-theme="light"]) .tachyon_proto-popover {
        background: var(--background-color-high, rgba(20, 24, 33, 0.97));
        color: var(--text-color-high, #f1f5f9);
        border-color: var(--border-color-medium, rgba(255, 255, 255, 0.16));
        box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    }
    :root:not([data-darkmode="false"]):not([data-theme="light"]) .tachyon_proto-popover__header {
        color: var(--tachyon-accent-text);
        border-bottom-color: var(--border-color-low, rgba(255, 255, 255, 0.12));
    }
    :root:not([data-darkmode="false"]):not([data-theme="light"]) .tachyon_proto-popover__label {
        color: var(--text-color-medium, #94a3b8);
    }
    :root:not([data-darkmode="false"]):not([data-theme="light"]) .tachyon_proto-popover__val {
        color: var(--text-color-high, #f8fafc);
    }
    :root:not([data-darkmode="false"]):not([data-theme="light"]) .tachyon_proto-popover__desc {
        color: var(--text-color-medium, #94a3b8);
        border-top-color: var(--border-color-low, rgba(255, 255, 255, 0.12));
    }
}

.tachyon_dashboard-page .btn.tachyon_dashboard-page__outbound-grid__item__copy-button,
.tachyon-section-inspector-modal .btn.tachyon_dashboard-page__outbound-grid__item__copy-button {
    width: 22px;
    height: 22px;
    min-width: 22px;
    min-height: 22px;
    padding: 1px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: center;
    flex: 0 0 auto;
    line-height: 1;
    margin: 0;
}

.tachyon_dashboard-page__outbound-grid__item__copy-button svg {
    width: 13px;
    height: 13px;
    display: block;
    flex: 0 0 auto;
}

.tachyon_dashboard-page__outbound-grid__item__footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 10px;
    min-width: 0;
}

.tachyon_dashboard-page__outbound-grid__item__type {
    min-width: 0;
    overflow-wrap: anywhere;
}

.tachyon_dashboard-page__outbound-grid__item__latency--empty {
    color: var(--primary-color-low, lightgray);
}

.tachyon_dashboard-page__outbound-grid__item__latency--green {
    color: var(--success, #30d158);
}

.tachyon_dashboard-page__outbound-grid__item__latency--yellow {
    color: var(--warn, #ff9f0a);
}

.tachyon_dashboard-page__outbound-grid__item__latency--red {
    color: var(--danger, #ff453a);
}

.tachyon_dashboard-page__outbound-grid__item__latency--clickable {
    cursor: pointer;
    user-select: none;
    transition: opacity 0.15s ease, background-color 0.15s ease;
    border-radius: 4px;
    padding: 1px 4px;
}

.tachyon_dashboard-page__outbound-grid__item__latency--clickable:hover {
    opacity: 0.8;
    background: rgba(128, 128, 128, 0.15);
}

.tachyon_dashboard-page__outbound-grid__item__latency--testing {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    opacity: 0.8;
}

.tachyon_dashboard-page__outbound-grid__item__latency--testing svg {
    width: 12px;
    height: 12px;
    display: block;
    flex: 0 0 auto;
}

.tachyon_dashboard-page__urltest-details {
    box-sizing: border-box;
    width: 100%;
    max-width: 100%;
    padding-top: 10px;
}

.tachyon_dashboard-page__urltest-details__params {
    display: grid;
    grid-template-columns: minmax(120px, max-content) minmax(0, 1fr);
    gap: 8px 16px;
    margin: 0 0 18px;
}

.tachyon_dashboard-page__urltest-details__param {
    display: contents;
}

.tachyon_dashboard-page__urltest-details__param dt {
    color: var(--text-color-medium, #666);
    line-height: 1.35;
}

.tachyon_dashboard-page__urltest-details__param dd {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    margin: 0;
}

.tachyon_dashboard-page__urltest-details__param dd span {
    min-width: 0;
    overflow-wrap: anywhere;
}

.tachyon_dashboard-page__urltest-details__url {
    min-width: 0;
    color: var(--tachyon-accent-text);
    text-decoration: none;
    overflow-wrap: anywhere;
}

.tachyon_dashboard-page__urltest-details__url:hover {
    text-decoration: underline;
}

.tachyon_dashboard-page__urltest-details__url-list {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 3px;
    min-width: 0;
    width: 100%;
}

.tachyon_dashboard-page__urltest-details__url-item {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 100%;
    font-size: 12px;
    line-height: 1.3;
}

.tachyon_dashboard-page__urltest-details__url-index {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 16px;
    height: 16px;
    padding: 0 4px;
    border-radius: 4px;
    font-size: 10px;
    font-weight: 600;
    font-family: var(--mono);
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 28%, transparent);
    flex-shrink: 0;
}

.tachyon_dashboard-page__urltest-details__live-check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
}

.tachyon_dashboard-page__urltest-details__live-timer {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 1px 7px;
    border-radius: 5px;
    font-size: 11px;
    font-weight: 600;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 30%, transparent);
}

.tachyon_dashboard-page__urltest-details__url-delays-trigger {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    margin-left: 4px;
    border-radius: 50%;
    font-size: 10px;
    font-weight: 600;
    font-family: var(--mono);
    color: var(--text-color-medium, #94a3b8);
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 32%, transparent);
    cursor: help;
    flex-shrink: 0;
    line-height: 1;
}

.tachyon_dashboard-page__urltest-details__url-delays-trigger:hover {
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 24%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 55%, transparent);
}

.tachyon_dashboard-page__urltest-details__url-delays-trigger .tachyon_proto-popover {
    left: auto;
    right: 0;
    min-width: 240px;
    max-width: 340px;
}

.tachyon_dashboard-page__urltest-details__selected-value {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    max-width: 100%;
    padding: 0;
    border: 0;
    color: inherit;
    background: transparent;
    box-sizing: border-box;
    line-height: 1.3;
}

.tachyon_dashboard-page__urltest-details__selected-name {
    min-width: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
}

.tachyon_dashboard-page__urltest-details__selected-type {
    color: var(--text-color-medium, #666);
}

.tachyon_dashboard-page__urltest-details__outbounds-title {
    margin-bottom: 8px;
    font-weight: 600;
}

.tachyon_dashboard-page__urltest-details__table {
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 100%;
    box-sizing: border-box;
    max-height: min(48vh, 480px);
    overflow-x: hidden;
    overflow-y: auto;
    padding-right: 4px;
}

.tachyon_dashboard-page__urltest-details__row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    min-width: 0;
    padding: 8px 10px;
    box-sizing: border-box;
    border: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.15));
    border-radius: 6px;
    background: var(--background-color-card, rgba(128, 128, 128, 0.04));
    transition: background 0.15s ease, border-color 0.15s ease;
}

.tachyon_dashboard-page__urltest-details__row:hover {
    background: rgba(128, 128, 128, 0.08);
}

.tachyon_dashboard-page__urltest-details__row--active {
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent);
    background: color-mix(in srgb, var(--tachyon-accent) 8%, transparent);
}

.tachyon_dashboard-page__urltest-details__row-name {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex: 1 1 auto;
}

.tachyon_dashboard-page__urltest-details__selected-value .tachyon_proto-popover,
.tachyon_dashboard-page__urltest-details__row:first-child .tachyon_proto-popover,
.tachyon_dashboard-page__urltest-details__row:nth-child(2) .tachyon_proto-popover {
    top: calc(100% + 6px);
    bottom: auto;
}

.tachyon_dashboard-page__urltest-details__row-name b {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    line-height: 1.3;
}

.tachyon_dashboard-page__urltest-details__priority-name {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

.tachyon_dashboard-page__urltest-details__priority-number {
    margin-right: 4px;
    color: var(--text2, #aaa);
    font-family: var(--mono);
    font-size: 12px;
    font-weight: 600;
    flex-shrink: 0;
}

.tachyon_dashboard-page__urltest-details__priority-level {
    padding: 1px 6px;
    border-radius: 4px;
    color: var(--text2, #aaa);
    background: rgba(128, 128, 128, 0.15);
    font-size: 11px;
    font-weight: 400;
    white-space: nowrap;
    max-width: 100%;
    min-width: 0;
    flex-shrink: 1;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon_dashboard-page__urltest-details__country-badge {
    display: inline-flex;
    align-items: center;
    user-select: none;
    padding: 2px 4px;
    border: 1px solid rgba(128, 128, 128, 0.25);
    border-radius: 4px;
    background: rgba(128, 128, 128, 0.15);
    line-height: 1;
    flex-shrink: 0;
}

.tachyon_dashboard-page__flag-emoji,
.tachyon_dashboard-page__country-chip__flag,
.tachyon_dashboard-page__urltest-details__country-badge {
    font-family: "Twemoji Country Flags", "Apple Color Emoji", "Segoe UI Emoji", "Noto Color Emoji", sans-serif;
    font-style: normal;
    font-weight: normal;
}

.tachyon_dashboard-page__urltest-details__priority-node {
    color: var(--text-color-high, #fff);
    font-weight: 600;
}

.tachyon_dashboard-page__urltest-details__row-type {
    font-size: 11px;
    color: var(--text-color-medium, #888);
    background: rgba(128, 128, 128, 0.12);
    padding: 1px 6px;
    border-radius: 4px;
    white-space: nowrap;
    flex-shrink: 0;
}

.tachyon_dashboard-page__urltest-details__row-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
}

.tachyon_dashboard-page__urltest-details__row-meta {
    display: flex;
    align-items: center;
    white-space: nowrap;
    min-width: 48px;
    justify-content: flex-end;
    font-weight: 500;
    font-size: 12px;
}

.tachyon_dashboard-page__urltest-details__select-btn {
    padding: 2px 10px !important;
    font-size: 12px !important;
    height: 26px !important;
    line-height: 20px !important;
    white-space: nowrap !important;
    border-radius: 4px !important;
    cursor: pointer;
}

.tachyon_dashboard-page__urltest-details__active-badge {
    display: inline-flex !important;
    align-items: center !important;
    gap: 4px !important;
    padding: 3px 8px !important;
    font-size: 11px !important;
    font-weight: 600 !important;
    color: var(--tachyon-accent-text) !important;
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent) !important;
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 34%, transparent) !important;
    border-radius: 4px !important;
    white-space: nowrap !important;
}

.tachyon_dashboard-page__urltest-details__copy-button {
    display: inline-flex !important;
    align-items: center !important;
    justify-content: center !important;
    flex: 0 0 26px !important;
    width: 26px !important;
    min-width: 26px !important;
    height: 26px !important;
    padding: 0 !important;
    box-sizing: border-box !important;
    border-radius: 5px !important;
    opacity: 0.85;
    transition: opacity 0.15s ease, border-color 0.15s ease;
}

.tachyon_dashboard-page__urltest-details__copy-button:hover {
    opacity: 1;
}

.tachyon_dashboard-page__urltest-details__copy-button svg {
    width: 15px !important;
    height: 15px !important;
    flex-shrink: 0 !important;
    display: block !important;
}

@media (max-width: 640px) {
    .tachyon_dashboard-page__urltest-details__selected-value {
        row-gap: 4px;
    }

    .tachyon_dashboard-page__urltest-details__row {
        flex-direction: column;
        align-items: stretch;
        gap: 6px;
        padding: 9px 10px;
    }

    .tachyon_dashboard-page__urltest-details__row-name {
        width: 100%;
        flex-wrap: wrap;
        row-gap: 4px;
    }

    .tachyon_dashboard-page__urltest-details__priority-name {
        flex-wrap: wrap;
        white-space: normal;
        overflow: visible;
    }

    .tachyon_dashboard-page__urltest-details__priority-node {
        min-width: 0;
        overflow-wrap: anywhere;
    }

    .tachyon_dashboard-page__urltest-details__row-actions {
        width: 100%;
        justify-content: space-between;
        padding-top: 6px;
        border-top: 1px solid var(--border);
    }

    .tachyon_dashboard-page__urltest-details__select-btn {
        min-height: 32px !important;
        height: 32px !important;
        padding: 0 12px !important;
    }

    .tachyon_dashboard-page__urltest-details__url-delays-trigger .tachyon_proto-popover {
        left: 0;
        right: auto;
        min-width: 200px;
        max-width: calc(100vw - 40px);
    }
}

.tachyon-nodes-view-switch,
.tachyon-sec-accordion__tabs {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 30px;
    padding: 3px;
    border-radius: 8px;
    background: var(--background-color-low, rgba(148, 163, 184, 0.08));
    border: 1px solid var(--border-color-low, rgba(148, 163, 184, 0.22));
    box-sizing: border-box;
    flex-shrink: 0;
}

.tachyon_dashboard-page .btn.tachyon-nodes-view-switch__btn,
.tachyon-section-inspector-modal .btn.tachyon-nodes-view-switch__btn,
.tachyon-nodes-view-switch__btn,
.tachyon_dashboard-page .btn.tachyon-sec-accordion__tab-btn,
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__tab-btn,
.tachyon-sec-accordion__tab-btn {
    display: inline-flex !important;
    align-items: center !important;
    justify-content: center !important;
    gap: 5px !important;
    height: 22px !important;
    min-height: 22px !important;
    width: auto !important;
    min-width: 0 !important;
    max-width: none !important;
    padding: 0 10px !important;
    margin: 0 !important;
    border: 1px solid transparent !important;
    border-radius: 6px !important;
    background: transparent !important;
    color: var(--text2, inherit) !important;
    font-size: 12px !important;
    font-weight: 600 !important;
    cursor: pointer;
    opacity: 1;
    line-height: 1 !important;
    box-shadow: none !important;
    white-space: nowrap !important;
    overflow: visible !important;
    text-overflow: clip !important;
    transition: background-color 0.15s ease, color 0.15s ease, border-color 0.15s ease, opacity 0.15s ease;
}

.tachyon_dashboard-page .btn.tachyon-nodes-view-switch__btn:hover:not(.is-active),
.tachyon-section-inspector-modal .btn.tachyon-nodes-view-switch__btn:hover:not(.is-active),
.tachyon-nodes-view-switch__btn:hover:not(.is-active),
.tachyon_dashboard-page .btn.tachyon-sec-accordion__tab-btn:hover:not(.is-active),
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__tab-btn:hover:not(.is-active),
.tachyon-sec-accordion__tab-btn:hover:not(.is-active) {
    background: rgba(148, 163, 184, 0.12) !important;
    color: var(--text-color-high, inherit) !important;
    opacity: 1;
}

.tachyon_dashboard-page .btn.tachyon-nodes-view-switch__btn.is-active,
.tachyon-section-inspector-modal .btn.tachyon-nodes-view-switch__btn.is-active,
.tachyon-nodes-view-switch__btn.is-active,
.tachyon_dashboard-page .btn.tachyon-sec-accordion__tab-btn.is-active,
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__tab-btn.is-active,
.tachyon-sec-accordion__tab-btn.is-active {
    background: color-mix(in srgb, var(--tachyon-accent) 22%, transparent) !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 38%, transparent) !important;
    color: var(--tachyon-accent-text) !important;
    opacity: 1;
    font-weight: 600 !important;
}

.tachyon-nodes-view-switch__btn svg,
.tachyon-sec-accordion__tab-btn svg {
    width: 12px;
    height: 12px;
    flex-shrink: 0;
    display: block;
}

.tachyon-dashboard-nodes-table-wrap {
    grid-column: 1 / -1;
    width: 100%;
    box-sizing: border-box;
    overflow-x: auto;
    border-radius: 8px;
    border: 1px solid var(--border-color-low, rgba(148, 163, 184, 0.2));
    background: var(--background-color-low, rgba(15, 23, 42, 0.18));
}

.tachyon-dashboard-nodes-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12.5px;
}

.tachyon-dashboard-nodes-table th,
.tachyon-dashboard-nodes-table td {
    padding: 7px 10px;
    text-align: left;
    border-bottom: 1px solid var(--border-color-low, rgba(148, 163, 184, 0.12));
    vertical-align: middle;
}

.tachyon-dashboard-nodes-table th {
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
    color: var(--text2, #94a3b8);
    background: var(--background-color-high, rgba(15, 23, 42, 0.35));
    white-space: nowrap;
}

.tachyon-dashboard-nodes-table__th--sortable {
    cursor: pointer;
    user-select: none;
}

.tachyon-dashboard-nodes-table__th--sortable:hover {
    color: var(--text-color-high, #e2e8f0);
}

.tachyon-dashboard-nodes-table tbody tr:last-child td {
    border-bottom: none;
}

.tachyon-dashboard-nodes-table__row:hover td {
    background: color-mix(in srgb, var(--tachyon-accent) 6%, transparent);
}

.tachyon-dashboard-nodes-table__row.is-active td {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
}

.tachyon-dashboard-nodes-table__cell--name {
    font-weight: 600;
    word-break: break-word;
}

.tachyon-dashboard-nodes-table__cell--exit-country {
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-dashboard-nodes-table__cell--exit-country-clickable {
    cursor: pointer;
}

.tachyon-dashboard-nodes-table__cell--exit-country-clickable:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 8%, transparent);
}

.tachyon-dashboard-nodes-table__exit-country-value {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    line-height: 1.2;
}

.tachyon-dashboard-nodes-table__exit-country-value.is-idle,
.tachyon-dashboard-nodes-table__exit-country-value.is-error {
    opacity: 0.65;
}

.tachyon-dashboard-nodes-table__exit-country-value svg.lucide-loader-circle {
    width: 12px;
    height: 12px;
    display: block;
    flex: 0 0 auto;
}

.tachyon-dashboard-nodes-table__th--latency,
.tachyon-dashboard-nodes-table__cell--latency {
    text-align: right;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-dashboard-nodes-table__th--actions,
.tachyon-dashboard-nodes-table__cell--actions {
    white-space: nowrap;
    width: 1%;
}

.tachyon-dashboard-nodes-table__actions,
.tachyon-dashboard-nodes-table__actions-wrap {
    display: inline-flex;
    flex-direction: row;
    flex-wrap: nowrap;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
}

html[data-tachyon-theme-scheme="light"] body #maincontent .tachyon-dashboard-nodes-table__actions-wrap .btn,
[id^="cbi-${TACHYON_CBI_PREFIX}"] .tachyon-dashboard-nodes-table__actions-wrap .btn,
[id^="cbi-${TACHYON_CBI_PREFIX}"] .tachyon-dashboard-nodes-table__actions-wrap button {
    background: transparent !important;
    background-color: transparent !important;
    border-color: transparent !important;
    color: var(--text2) !important;
    width: 26px !important;
    min-height: 26px !important;
    padding: 0 !important;
}

html[data-tachyon-theme-scheme="light"] body #maincontent .tachyon-dashboard-nodes-table__actions-wrap .btn:hover:not(:disabled),
[id^="cbi-${TACHYON_CBI_PREFIX}"] .tachyon-dashboard-nodes-table__actions-wrap .btn:hover:not(:disabled),
[id^="cbi-${TACHYON_CBI_PREFIX}"] .tachyon-dashboard-nodes-table__actions-wrap button:hover:not(:disabled) {
    background: var(--hover) !important;
    background-color: var(--hover) !important;
    border-color: var(--border) !important;
    color: var(--text) !important;
}

.tachyon_dashboard-page__urltest-details__copy-placeholder {
    display: block;
    width: 24px;
    min-width: 24px;
    height: 1px;
}

.tachyon_dashboard-page__urltest-details__empty {
    margin-top: 4px;
    padding: 24px 0;
    border: 1px dashed var(--border-color-high, #555);
    border-radius: 4px;
    color: var(--text-color-medium, #888);
    background: rgba(128, 128, 128, 0.02);
    font-style: italic;
    text-align: center;
}

.tachyon_dashboard-page__urltest-details__footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin-top: 16px;
    padding-top: 12px;
    border-top: 1px solid var(--border-color-low, rgba(128, 128, 128, 0.2));
}

@media (max-width: 560px) {
    .tachyon_dashboard-page__urltest-details__params {
        grid-template-columns: 1fr;
    }

    .tachyon_dashboard-page__urltest-details__row {
        flex-wrap: wrap;
        gap: 6px;
    }

    .tachyon_dashboard-page__urltest-details__row-actions {
        width: 100%;
        justify-content: flex-end;
    }
}

.tachyon_dashboard-page__country-chips-container {
    grid-column: 1 / -1;
    width: 100%;
    margin-bottom: 6px;
    padding: 8px 12px 10px 12px;
    border-radius: 6px;
    background: rgba(120, 120, 120, 0.05);
    border: 1px dashed var(--border-color-medium, rgba(120, 120, 120, 0.25));
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 8px;
}

.tachyon_dashboard-page__country-chips-container--collapsed {
    padding: 8px 12px;
}

.tachyon_dashboard-page__country-chips-container--collapsed .tachyon_dashboard-page__country-chips-body {
    display: none;
}

.tachyon_dashboard-page__country-chips__header {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
    color: var(--text-color-medium, rgba(160, 160, 160, 0.9));
    padding-left: 2px;
    cursor: pointer;
    user-select: none;
}

.tachyon_dashboard-page__country-chips__header:hover {
    color: var(--text-color-high, inherit);
}

.tachyon_dashboard-page__country-chips-body {
    display: flex;
    flex-direction: column;
    gap: 8px;
}

.tachyon_dashboard-page__region-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
}

.tachyon_dashboard-page__region-tab {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 8px;
    margin: 0 !important;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    border-radius: 6px;
    border: 1px solid var(--border-color-medium, rgba(120, 120, 120, 0.28));
    background: var(--background-color-medium, rgba(120, 120, 120, 0.06));
    color: var(--text-color-medium, inherit);
    cursor: pointer;
    transition: background-color 0.15s cubic-bezier(0.22, 1, 0.36, 1), border-color 0.15s cubic-bezier(0.22, 1, 0.36, 1), color 0.15s cubic-bezier(0.22, 1, 0.36, 1);
    user-select: none;
    box-sizing: border-box;
}

.tachyon_dashboard-page__region-tab:hover {
    background: var(--background-color-high, rgba(120, 120, 120, 0.16));
    border-color: var(--border-color-high, rgba(120, 120, 120, 0.45));
}

.tachyon_dashboard-page__region-tab--active {
    background: color-mix(in srgb, var(--tachyon-accent) 16%, transparent) !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent) !important;
    color: var(--tachyon-accent-text) !important;
    font-weight: 600;
    box-shadow: none;
}

.tachyon_dashboard-page__region-tab--active:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 24%, transparent) !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 55%, transparent) !important;
}

.tachyon_dashboard-page__region-tab--active .tachyon_dashboard-page__region-tab__name {
    color: var(--tachyon-accent-text) !important;
}

.tachyon_dashboard-page__region-tab--active .tachyon_dashboard-page__country-chip__count {
    background: color-mix(in srgb, var(--tachyon-accent) 24%, transparent) !important;
    color: var(--text) !important;
}

.tachyon_dashboard-page__region-tab__name {
    font-weight: 600;
    font-size: 11px;
}

.tachyon_dashboard-page__country-chip-divider {
    width: 2px;
    height: 18px;
    background: var(--border-color-high, rgba(120, 120, 120, 0.4));
    margin: 0 3px;
    border-radius: 1px;
    flex-shrink: 0;
}

.tachyon_dashboard-page__country-chips {
    grid-column: 1 / -1;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    padding: 2px 0 2px 0;
}

.tachyon_dashboard-page__country-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    margin: 0 !important;
    font-size: 12px;
    font-weight: 500;
    line-height: 1.2;
    border-radius: 6px;
    border: 1px solid var(--border-color-medium, rgba(120, 120, 120, 0.35));
    background: var(--background-color-medium, rgba(120, 120, 120, 0.08));
    color: var(--text-color-high, inherit);
    cursor: pointer;
    transition: background-color 0.15s cubic-bezier(0.22, 1, 0.36, 1), border-color 0.15s cubic-bezier(0.22, 1, 0.36, 1), color 0.15s cubic-bezier(0.22, 1, 0.36, 1);
    user-select: none;
    box-sizing: border-box;
}

.tachyon_dashboard-page__country-chip:hover {
    background: var(--background-color-high, rgba(120, 120, 120, 0.22));
    border-color: var(--border-color-high, rgba(120, 120, 120, 0.6));
}

.tachyon_dashboard-page__country-chip--active {
    background: color-mix(in srgb, var(--tachyon-accent) 16%, transparent) !important;
    color: var(--tachyon-accent-text) !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent) !important;
    box-shadow: none;
}

.tachyon_dashboard-page__country-chip--active:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 24%, transparent) !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 55%, transparent) !important;
}

.tachyon_dashboard-page__country-chip__flag {
    font-size: 16px;
    line-height: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
}

.tachyon_dashboard-page__country-chip__name {
    font-weight: 600;
    font-size: 12px;
    line-height: 1.2;
}

.tachyon_dashboard-page__country-chip__count {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    line-height: 1;
    padding: 2px 6px;
    border-radius: 5px;
    background: rgba(128, 128, 128, 0.22);
    color: var(--text-color-high, currentColor);
    min-width: 16px;
    text-align: center;
}

.tachyon_dashboard-page__country-chip--active .tachyon_dashboard-page__country-chip__count {
    background: color-mix(in srgb, var(--tachyon-accent) 24%, transparent);
    color: var(--text);
}

.tachyon_dashboard-page__country-chip__latency {
    display: inline-flex;
    align-items: center;
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    line-height: 1;
    padding: 2px 6px;
    border-radius: 5px;
}

.tachyon_dashboard-page__country-chip__latency--fast {
    background: var(--success-soft);
    color: var(--success);
}

.tachyon_dashboard-page__country-chip__latency--medium {
    background: var(--warn-soft);
    color: var(--warn);
}

.tachyon_dashboard-page__country-chip__latency--slow {
    background: var(--danger-soft);
    color: var(--danger);
}

.tachyon_dashboard-page__country-chip--active .tachyon_dashboard-page__country-chip__latency {
    background: var(--accent);
    color: var(--accent-fg, #ffffff);
}

.tachyon_dashboard-page__country-meta {
    margin-top: 6px;
    margin-bottom: 2px;
}

.tachyon_dashboard-page__auto-groups {
    grid-column: 1 / -1;
    width: 100%;
    margin-bottom: 8px;
    padding: 10px 12px 12px 12px;
    border-radius: 6px;
    background: rgba(120, 120, 120, 0.05);
    border: 1px dashed var(--border-color-medium, rgba(120, 120, 120, 0.25));
    box-sizing: border-box;
}

.tachyon_dashboard-page__auto-groups--collapsed {
    padding: 8px 12px;
}

.tachyon_dashboard-page__auto-groups--collapsed .tachyon_dashboard-page__auto-groups__header {
    margin-bottom: 0;
}

.tachyon_dashboard-page__auto-groups--collapsed .tachyon_dashboard-page__auto-groups-grid {
    display: none;
}

.tachyon_dashboard-page__auto-groups__header {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
    color: var(--text-color-medium, rgba(160, 160, 160, 0.9));
    margin-bottom: 10px;
    padding-left: 2px;
    cursor: pointer;
    user-select: none;
}

.tachyon_dashboard-page__auto-groups__header:hover {
    color: var(--text-color-high, inherit);
}

.tachyon_dashboard-page__auto-groups__icon {
    display: inline-flex;
    align-items: center;
    font-size: 13px;
    color: var(--warn);
}

.tachyon_dashboard-page__auto-groups__count {
    font-size: 11px;
    padding: 0 5px;
    border-radius: 5px;
    background: rgba(120, 120, 120, 0.18);
    color: var(--text-color-high, inherit);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
}

.tachyon_dashboard-page__auto-groups-grid {
    display: grid;
    grid-template-columns: repeat(var(--dashboard-grid-columns, 2), minmax(0, 1fr));
    grid-gap: 10px;
}

.tachyon_dashboard-page__outbound-grid__item--auto-group {
    background: var(--background-color-medium, rgba(120, 120, 120, 0.08));
    border-color: var(--border-color-medium, rgba(120, 120, 120, 0.35));
}

.tachyon_dashboard-page__outbound-grid__item--auto-group.tachyon_dashboard-page__outbound-grid__item--active {
    border-color: var(--tachyon-accent) !important;
    background: color-mix(in srgb, var(--tachyon-accent) 8%, transparent) !important;
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--tachyon-accent) 35%, transparent) !important;
}

.tachyon-service-key {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-weight: 600;
    font-size: 12px;
    min-width: 0;
}

.tachyon-service-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex-shrink: 0;
    display: inline-block;
}

.tachyon-service-dot--online {
    background: var(--success);
}

.tachyon-service-dot--offline {
    background: var(--danger);
}

.tachyon-service-name {
    color: var(--text-color-high, inherit);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon-service-value {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
    justify-content: flex-end;
}

.tachyon-service-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 1px 6px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    font-variant-numeric: tabular-nums;
    box-sizing: border-box;
    white-space: nowrap;
    text-align: center;
}

.tachyon-service-pill--ram {
    background: rgba(148, 163, 184, 0.08);
    color: var(--text-color-high, #e2e8f0);
    border: 1px solid rgba(148, 163, 184, 0.2);
    width: 58px;
    min-width: 58px;
}

.tachyon-service-pill--uptime {
    background: rgba(148, 163, 184, 0.05);
    color: var(--text-color-medium, #94a3b8);
    border: 1px solid rgba(148, 163, 184, 0.16);
    font-weight: 500;
    width: 68px;
    min-width: 68px;
}

.tachyon-route-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11.5px;
    font-weight: 600;
    line-height: 1.2;
    box-sizing: border-box;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 175px;
}

.tachyon-route-pill--server {
    color: var(--text-color-high, #e2e8f0);
    background: rgba(148, 163, 184, 0.08);
    border: 1px solid rgba(148, 163, 184, 0.2);
}

.tachyon-route-pill--selector {
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 26%, transparent);
}

.tachyon-protocol-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    background: rgba(148, 163, 184, 0.08);
    color: var(--text-color-high, #e2e8f0);
    border: 1px solid rgba(148, 163, 184, 0.2);
    box-sizing: border-box;
    white-space: nowrap;
    text-align: center;
}

.tachyon-mode-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    background: rgba(120, 120, 120, 0.1);
    color: var(--text-color-medium, #94a3b8);
    border: 1px solid rgba(120, 120, 120, 0.22);
    box-sizing: border-box;
    white-space: nowrap;
    text-align: center;
}

.tachyon-mode-pill--active {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    color: var(--tachyon-accent-text);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 28%, transparent);
}

.tachyon-stat-value {
    display: inline-flex;
    align-items: center;
    font-size: 12px;
    font-weight: 500;
    line-height: 1.3;
    color: var(--text);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-stat-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    box-sizing: border-box;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-stat-pill--down {
    background: rgba(148, 163, 184, 0.08);
    color: var(--text-color-high, #e2e8f0);
    border: 1px solid rgba(148, 163, 184, 0.2);
}

.tachyon-stat-pill--up {
    background: rgba(148, 163, 184, 0.05);
    color: var(--text-color-medium, #94a3b8);
    border: 1px solid rgba(148, 163, 184, 0.16);
}

.tachyon-stat-pill--conns {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    color: var(--tachyon-accent-text);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 26%, transparent);
}

.tachyon-latency-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    box-sizing: border-box;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-latency-pill--fast {
    background: var(--success-soft);
    color: var(--success);
    border: 1px solid var(--success-border);
}

.tachyon-latency-pill--medium {
    background: var(--warn-soft);
    color: var(--warn);
    border: 1px solid var(--warn-border);
}

.tachyon-latency-pill--slow {
    background: var(--danger-soft);
    color: var(--danger);
    border: 1px solid var(--danger-border);
}

.tachyon-latency-pill--neutral {
    background: rgba(120, 120, 120, 0.12);
    color: var(--text-color-medium, #94a3b8);
    border: 1px solid rgba(120, 120, 120, 0.25);
}

.tachyon-service-pill--version {
    background: rgba(120, 120, 120, 0.12);
    color: var(--text-color-medium, #94a3b8);
    font-weight: 500;
    padding: 1px 7px;
}

.tachyon-service-pill--active {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    color: var(--tachyon-accent-text);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 28%, transparent);
    padding: 1px 8px;
}

.tachyon-service-pill--stopped {
    background: var(--danger-soft);
    color: var(--danger);
    border: 1px solid var(--danger-border);
    padding: 1px 9px;
    width: auto;
}

.tachyon-service-pill--empty {
    opacity: 0.35;
    background: transparent !important;
    border-color: transparent !important;
}

.tachyon-collapsible-title {
    cursor: pointer;
    user-select: none;
}

.tachyon-clients-container {
    padding: 8px 4px 4px;
    display: block !important;
}

.tachyon-clients-empty {
    height: 60px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 13px;
    color: var(--text-color-medium, #94a3b8);
}

.tachyon-client-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 7px 10px;
    border-radius: 6px;
    border-bottom: 1px solid rgba(128, 128, 128, 0.1);
    transition: background-color 0.15s ease;
    gap: 12px;
}

.tachyon-client-row:last-child {
    border-bottom: none;
}

.tachyon-client-row:hover {
    background: rgba(128, 128, 128, 0.05);
}

.tachyon-client-row__info {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: nowrap;
    min-width: 0;
    flex: 1 1 auto;
}

.tachyon-client-row__name {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-color-high, inherit);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon-client-row__name-badge {
    display: inline-flex;
    align-items: center;
    justify-content: flex-start;
    padding: 1px 8px;
    height: 20px;
    border-radius: 6px;
    font-size: 12px;
    font-weight: 600;
    line-height: 1.2;
    width: 175px;
    min-width: 175px;
    max-width: 175px;
    flex: 0 0 175px;
    box-sizing: border-box;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}

.tachyon-client-row__name-badge--host {
    color: var(--text-color-high, #e2e8f0);
    background: rgba(148, 163, 184, 0.08);
    border: 1px solid rgba(148, 163, 184, 0.2);
}

.tachyon-client-row__name-badge--mac {
    font-family: var(--mono);
    font-size: 11.5px;
    font-weight: 500;
    color: var(--text2);
    background: rgba(148, 163, 184, 0.08);
    border: 1px solid rgba(148, 163, 184, 0.2);
    letter-spacing: 0.2px;
    position: relative;
    cursor: help;
    overflow: visible;
    text-overflow: clip;
}

.tachyon-client-row__name-badge--router {
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 26%, transparent);
}

.tachyon-client-row__name--mono {
    font-family: var(--mono);
    font-size: 12.5px;
}

.tachyon-client-row__ip {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    text-align: center;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11.5px;
    font-family: var(--mono);
    font-weight: 500;
    line-height: 1.2;
    color: var(--text-color-medium, #94a3b8);
    background: rgba(148, 163, 184, 0.06);
    border: 1px solid rgba(148, 163, 184, 0.18);
    width: 120px;
    min-width: 120px;
    max-width: 120px;
    flex: 0 0 120px;
    box-sizing: border-box;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-client-row__ip--standalone {
    font-size: 12.5px;
    font-weight: 600;
    margin-left: 183px;
}

.tachyon-client-row__conns {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    text-align: center;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 26%, transparent);
    width: 68px;
    min-width: 68px;
    max-width: 68px;
    flex: 0 0 68px;
    box-sizing: border-box;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-client-row__traffic {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
    flex: 0 0 170px;
    justify-content: flex-end;
}

.tachyon-traffic-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    text-align: center;
    padding: 1px 7px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.2;
    width: 82px;
    min-width: 82px;
    max-width: 82px;
    flex: 0 0 82px;
    box-sizing: border-box;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
}

.tachyon-traffic-pill--down {
    background: rgba(148, 163, 184, 0.08);
    color: var(--text-color-high, #e2e8f0);
    border: 1px solid rgba(148, 163, 184, 0.2);
}

.tachyon-traffic-pill--up {
    background: rgba(148, 163, 184, 0.05);
    color: var(--text-color-medium, #94a3b8);
    border: 1px solid rgba(148, 163, 184, 0.16);
}

@media (max-width: 680px) {
    .tachyon-client-row {
        flex-direction: column;
        align-items: flex-start;
        gap: 6px;
    }
    .tachyon-client-row__info {
        flex-wrap: wrap;
        width: 100%;
    }
    .tachyon-client-row__name-badge {
        width: auto;
        min-width: 0;
        max-width: 100%;
        flex: 0 1 auto;
    }
    .tachyon-client-row__ip {
        width: auto;
        min-width: 0;
        max-width: 100%;
        flex: 0 1 auto;
    }
    .tachyon-client-row__ip--standalone {
        margin-left: 0;
    }
    .tachyon-client-row__conns {
        width: auto;
        min-width: 0;
        flex: 0 1 auto;
    }
    .tachyon-client-row__traffic {
        align-self: flex-end;
        flex: 0 0 auto;
    }
    .tachyon-traffic-pill {
        width: auto;
        min-width: 65px;
        flex: 0 0 auto;
    }
    .tachyon_dashboard-page__top-domains-list {
        grid-template-columns: 1fr;
    }
}

/* ── Inbound Servers Widget (Dashboard) & Servers Tab Overview ─────────── */

.tachyon-inbounds-fullwidth-slot {
    grid-column: 1 / -1;
    min-width: 0;
}

.tachyon-inbounds-fullwidth-slot:empty {
    display: none;
}

.tachyon-inbounds-collapsible-card {
    min-height: 0 !important;
    padding: 9px 12px;
}

.tachyon-inbounds-collapsible-card--collapsed {
    padding: 7px 12px;
}

.tachyon-inbounds-collapsible__header {
    cursor: pointer;
    user-select: none;
    flex-wrap: wrap;
    row-gap: 6px;
}

.tachyon-inbounds-collapsible__header .tachyon-inbound-card__header-actions > .tachyon-stat-pill,
.tachyon-inbounds-collapsible__header .tachyon-inbound-card__header-actions > .tachyon-traffic-pill {
    background: transparent;
    border: none;
    width: auto;
    min-width: 0;
    max-width: none;
    flex: 0 0 auto;
    height: auto;
    padding: 0 4px;
    font-size: 11px;
    font-weight: 500;
}

.tachyon-inbounds-collapsible__header .tachyon-inbound-card__header-actions > .tachyon-stat-pill--conns {
    color: var(--text);
}

.tachyon-inbounds-collapsible__header .tachyon-inbound-card__header-actions > .tachyon-traffic-pill--down {
    padding-left: 8px;
    border-left: 1px solid var(--border);
    border-radius: 0;
}

.tachyon-inbounds-collapsible__header--collapsed {
    margin-bottom: 0;
    padding-bottom: 0;
    border-bottom: none;
}

.tachyon-inbounds-collapsible__title-group {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
}

.tachyon-inbounds-chevron {
    color: var(--text-color-medium, #94a3b8);
    flex-shrink: 0;
}

.tachyon-dual-card__badge--clickable {
    appearance: none;
    -webkit-appearance: none;
    cursor: pointer;
    line-height: 1.35;
    transition: background-color 0.15s ease, border-color 0.15s ease;
}

.tachyon-dual-card__badge--clickable:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 20%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent);
}

.tachyon-inbound-collapse-btn {
    appearance: none;
    -webkit-appearance: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 1px 8px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    line-height: 1.35;
    color: var(--text-color-medium, #94a3b8);
    background: rgba(148, 163, 184, 0.08);
    border: 1px solid rgba(148, 163, 184, 0.2);
    cursor: pointer;
    transition: background-color 0.15s ease, color 0.15s ease, border-color 0.15s ease;
}

.tachyon-inbound-collapse-btn:hover {
    color: var(--text-color-high, #f8fafc);
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 36%, transparent);
}

.tachyon-inbounds-active-clients-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-bottom: 8px;
    padding-bottom: 7px;
    border-bottom: 1px dashed rgba(128, 128, 128, 0.16);
}

.tachyon-inbounds-client-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 8px;
    border-radius: 6px;
    font-size: 11.5px;
    background: rgba(148, 163, 184, 0.06);
    border: 1px solid rgba(148, 163, 184, 0.18);
}

.tachyon-inbounds-client-chip__name {
    font-weight: 600;
    color: var(--text-color-high, inherit);
}

.tachyon-inbounds-chip-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 285px), 1fr));
    gap: 8px;
    min-width: 0;
}

.tachyon-inbound-card,
.tachyon-inbound-chip {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 7px;
    padding: 7px 9px;
    border-radius: 8px;
    background: rgba(128, 128, 128, 0.045);
    border: 1px solid rgba(128, 128, 128, 0.14);
    cursor: pointer;
    min-width: 0;
    box-sizing: border-box;
    transition: background-color 0.15s ease, border-color 0.15s ease, box-shadow 0.15s ease;
}

.tachyon-inbound-card:hover,
.tachyon-inbound-chip:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 6%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 32%, transparent);
}

.tachyon-inbound-card--selected,
.tachyon-inbound-chip--selected {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 42%, transparent);
}

.tachyon-inbound-card__top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-width: 0;
    width: 100%;
}

.tachyon-inbound-card__title-group,
.tachyon-inbound-chip__left {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    flex: 1 1 auto;
    overflow: hidden;
}

.tachyon-inbound-card__name,
.tachyon-inbound-chip__name {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text-color-high, inherit);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon-inbound-card__badges {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    flex-shrink: 0;
}

.tachyon-inbound-card__bottom {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-width: 0;
    width: 100%;
}

.tachyon-inbound-card__metrics {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    flex: 1 1 auto;
    overflow: hidden;
    flex-wrap: wrap;
}

.tachyon-inbound-card__actions,
.tachyon-inbound-chip__right {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
    margin-left: auto;
}

.tachyon-stat-pill--idle {
    background: var(--hover);
    color: var(--text2);
    border: 1px solid var(--border);
}

.tachyon-port-pill--online {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent) !important;
    color: var(--tachyon-accent-text) !important;
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 28%, transparent) !important;
    font-weight: 600;
}

.tachyon-port-pill--offline {
    background: var(--danger-soft) !important;
    color: var(--danger) !important;
    border: 1px solid var(--danger-border) !important;
    font-weight: 600;
}

.tachyon-inbound-clients-modal {
    display: flex;
    flex-direction: column;
    gap: 12px;
    width: 100%;
    min-width: 0;
    max-width: 760px;
}

.tachyon-inbound-clients-modal__summary {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(128, 128, 128, 0.06);
    border: 1px solid rgba(128, 128, 128, 0.14);
}

.tachyon-inbound-clients-modal__table-wrap {
    max-height: 420px;
    overflow-y: auto;
    border-radius: 8px;
    border: 1px solid rgba(128, 128, 128, 0.14);
}

.tachyon-inbound-clients-modal__table {
    width: 100%;
    margin: 0 !important;
    border-collapse: collapse;
}

.tachyon-inbound-clients-modal__table th {
    position: sticky;
    top: 0;
    background: var(--surface, var(--background-color, #18181e));
    z-index: 1;
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
    padding: 8px 10px;
}

.tachyon-inbound-clients-modal__table td {
    padding: 7px 10px;
    font-size: 12px;
    vertical-align: middle;
    border-top: 1px solid rgba(128, 128, 128, 0.08);
}

.tachyon-inbound-clients-modal__table tr:last-child td {
    border-bottom: none;
}

.tachyon-inbound-clients-modal__empty {
    text-align: center;
    padding: 32px 16px;
    color: var(--text-color-medium, #94a3b8);
}

.tachyon-inbound-clients-modal__client-cell {
    display: inline-flex;
    align-items: center;
    gap: 6px;
}

.tachyon-traffic-pill--compact {
    width: auto;
    min-width: 0;
    max-width: none;
    flex: 0 0 auto;
    padding: 1px 6px;
    font-size: 10.5px;
    line-height: 1.3;
}

.tachyon-dual-card__items--scrollable,
.tachyon-inbounds-scroll-list {
    max-height: 108px;
    overflow-y: auto;
    padding-right: 4px;
    scrollbar-width: thin;
}

.tachyon-dual-card__row--clickable,
.tachyon-inbound-row {
    cursor: pointer;
    border-radius: 6px;
    padding: 2px 6px;
    margin: 0 -6px;
    transition: background-color 0.15s ease;
}

.tachyon-dual-card__row--clickable:hover,
.tachyon-inbound-row:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 8%, transparent);
}

.tachyon-inbound-row--selected {
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
}

.tachyon-inbound-row__key {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    max-width: 100%;
}

.tachyon-inbound-row__gear {
    opacity: 0.55;
    flex-shrink: 0;
    transition: opacity 0.15s ease;
}

.tachyon-inbound-row:hover .tachyon-inbound-row__gear {
    opacity: 0.95;
}

.tachyon-inbound-mini-btn {
    appearance: none;
    -webkit-appearance: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 20px;
    padding: 0;
    margin: 0;
    border-radius: 5px;
    border: 1px solid rgba(148, 163, 184, 0.22);
    background: rgba(148, 163, 184, 0.08);
    color: var(--text-color-medium, #94a3b8);
    font-size: 11px;
    line-height: 1;
    cursor: pointer;
    flex-shrink: 0;
    transition: background-color 0.15s ease, color 0.15s ease, border-color 0.15s ease;
}

.tachyon-inbound-mini-btn:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 16%, transparent);
    border-color: color-mix(in srgb, var(--tachyon-accent) 40%, transparent);
    color: var(--text-color-high, #f8fafc);
}

.tachyon-inbound-card__header-actions {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
}

.tachyon-inbound-filter-pill {
    appearance: none;
    -webkit-appearance: none;
    display: inline-flex;
    align-items: center;
    padding: 1px 8px;
    height: 20px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    color: var(--tachyon-accent-text);
    background: color-mix(in srgb, var(--tachyon-accent) 12%, transparent);
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 30%, transparent);
    cursor: pointer;
}

.tachyon-inbound-filter-pill:hover {
    background: color-mix(in srgb, var(--tachyon-accent) 20%, transparent);
}

.tachyon-servers-overview-card {
    margin: 6px 0 12px;
}

.tachyon-inbound-card--disabled {
    opacity: 0.6;
}

.tachyon-inbound-card--highlight {
    outline: 2px solid var(--tachyon-accent);
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--tachyon-accent) 18%, transparent);
    transition: outline 0.25s ease, box-shadow 0.25s ease;
}

.tachyon-inbound-chip--error {
    border-color: var(--danger-border) !important;
    background: var(--danger-soft) !important;
}

.tachyon-inbound-chip__error-pill {
    display: inline-flex;
    align-items: center;
    padding: 1px 5px;
    border-radius: 5px;
    font-size: 10px;
    font-weight: 600;
    color: var(--danger);
    background: var(--danger-soft);
    border: 1px solid var(--danger-border);
}

.tachyon-inbound-error-banner,
.tachyon_dashboard-page__outbound-section__error-banner {
    margin: 6px 12px 8px;
    padding: 8px 11px;
    border-radius: 8px;
    background: var(--danger-soft);
    border: 1px solid var(--danger-border);
    color: var(--text);
    font-size: 12px;
    line-height: 1.45;
}

.tachyon_dashboard-page__outbound-section__error-banner__title {
    font-weight: 600;
    color: var(--danger);
    margin-bottom: 3px;
}

.tachyon_dashboard-page__outbound-section__error-banner__text,
.tachyon-inbound-error-banner__item {
    word-break: break-word;
    opacity: 0.95;
}

.tachyon-inbound-error-banner__item + .tachyon-inbound-error-banner__item {
    margin-top: 4px;
    padding-top: 4px;
    border-top: 1px dashed var(--danger-border);
}

.tachyon_dashboard-section-item {
    display: flex;
    flex-direction: column;
    gap: 0;
    width: 100%;
    min-width: 0;
}

.tachyon_dashboard-section-accordion,
.tachyon-routing-row__accordion {
    grid-column: 1 / -1;
    margin-top: -5px;
    margin-bottom: 6px;
    padding: 12px 14px;
    border-radius: 0 0 12px 12px;
    border: 1px solid color-mix(in srgb, var(--tachyon-accent) 35%, transparent);
    border-top: 1px solid var(--border-color-low, color-mix(in srgb, var(--tachyon-accent) 18%, transparent));
    background: var(--tachyon-bg-card, rgba(128, 128, 128, 0.05));
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
}

.tachyon_dashboard-section-accordion {
    display: none;
}

.tachyon_dashboard-section-accordion.is-open {
    display: block;
}

.tachyon-routing-row.is-expanded,
.tachyon-routing-bento-card.is-expanded,
.tachyon-routing-compact-tile.is-expanded,
.tachyon-routing-matrix-card.is-expanded {
    border-bottom-left-radius: 0 !important;
    border-bottom-right-radius: 0 !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 45%, transparent) !important;
}

.tachyon_dashboard-section-accordion > .tachyon_dashboard-page__outbound-section,
.tachyon-routing-row__accordion .tachyon_dashboard-page__outbound-section,
.tachyon-sec-accordion__inner .tachyon_dashboard-page__outbound-section {
    margin: 0 !important;
    border: 0 !important;
    padding: 0 !important;
    background: transparent !important;
    box-shadow: none !important;
}

.tachyon-sec-accordion__inner {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 100%;
    min-width: 0;
}

.tachyon-sec-accordion__header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px 12px;
    width: 100%;
    min-width: 0;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--border-color-low, rgba(148, 163, 184, 0.14));
}

.tachyon-sec-accordion__header > .tachyon-sec-modal-tabs {
    margin: 0 !important;
}

.tachyon-sec-accordion__actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: 8px;
    margin-left: auto;
}

.tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn,
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn,
.btn.tachyon-sec-accordion__action-btn {
    display: inline-flex !important;
    align-items: center !important;
    justify-content: center !important;
    gap: 6px !important;
    height: 30px !important;
    min-height: 30px !important;
    width: auto !important;
    min-width: 0 !important;
    padding: 0 11px !important;
    margin: 0 !important;
    border-radius: 8px !important;
    font-size: 12px !important;
    font-weight: 600 !important;
    line-height: 1 !important;
    white-space: nowrap !important;
    color: var(--text-color-high, inherit) !important;
    background: var(--background-color-low, rgba(148, 163, 184, 0.08)) !important;
    border: 1px solid var(--border-color-low, rgba(148, 163, 184, 0.22)) !important;
    box-shadow: none !important;
    cursor: pointer;
    transition: border-color 0.15s ease, background-color 0.15s ease, color 0.15s ease;
}

.tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn:hover:not([disabled]),
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn:hover:not([disabled]),
.btn.tachyon-sec-accordion__action-btn:hover:not([disabled]) {
    border-color: color-mix(in srgb, var(--tachyon-accent) 45%, transparent) !important;
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent) !important;
    color: var(--tachyon-accent-text) !important;
}

.tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn--primary,
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn--primary,
.btn.tachyon-sec-accordion__action-btn--primary {
    background: color-mix(in srgb, var(--tachyon-accent) 14%, transparent) !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 34%, transparent) !important;
    color: var(--tachyon-accent-text) !important;
}

.tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn--primary:hover:not([disabled]),
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn--primary:hover:not([disabled]),
.btn.tachyon-sec-accordion__action-btn--primary:hover:not([disabled]) {
    background: color-mix(in srgb, var(--tachyon-accent) 24%, transparent) !important;
    border-color: color-mix(in srgb, var(--tachyon-accent) 52%, transparent) !important;
    color: var(--tachyon-accent-text) !important;
}

.tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn svg,
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn svg,
.btn.tachyon-sec-accordion__action-btn svg {
    width: 13px;
    height: 13px;
    flex-shrink: 0;
    display: block;
}

.tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn[disabled],
.tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn[disabled],
.btn.tachyon-sec-accordion__action-btn[disabled] {
    opacity: 0.6;
    cursor: not-allowed;
}

@media (max-width: 768px) {
    .tachyon-sec-accordion__header {
        flex-direction: column;
        align-items: stretch;
        gap: 8px;
    }

    .tachyon-sec-accordion__tabs {
        width: 100%;
        display: flex;
    }

    .tachyon_dashboard-page .btn.tachyon-sec-accordion__tab-btn,
    .tachyon-section-inspector-modal .btn.tachyon-sec-accordion__tab-btn,
    .tachyon-sec-accordion__tab-btn {
        flex: 1 1 auto !important;
        min-width: 0 !important;
        padding: 0 6px !important;
        font-size: 11px !important;
        overflow: hidden !important;
        text-overflow: ellipsis !important;
    }

    .tachyon-sec-accordion__actions {
        width: 100%;
        margin-left: 0;
        justify-content: flex-start;
        flex-wrap: wrap;
        gap: 6px;
    }

    .tachyon-sec-accordion__actions > .tachyon-nodes-view-switch {
        order: 1;
        flex: 1 1 auto;
        min-width: 0;
        display: flex;
    }

    .tachyon-sec-accordion__actions > .tachyon-nodes-view-switch > .btn.tachyon-nodes-view-switch__btn {
        flex: 1 1 0 !important;
        padding: 0 6px !important;
        font-size: 11px !important;
    }

    .tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn--sm,
    .tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn--sm,
    .btn.tachyon-sec-accordion__action-btn--sm {
        order: 2;
        flex: 0 0 34px !important;
        width: 34px !important;
        padding: 0 !important;
    }

    .tachyon_dashboard-page .btn.tachyon-sec-accordion__action-btn:not(.tachyon-sec-accordion__action-btn--sm),
    .tachyon-section-inspector-modal .btn.tachyon-sec-accordion__action-btn:not(.tachyon-sec-accordion__action-btn--sm),
    .btn.tachyon-sec-accordion__action-btn:not(.tachyon-sec-accordion__action-btn--sm) {
        order: 3;
        flex: 1 1 100% !important;
        width: 100% !important;
        min-width: 0 !important;
    }
}

.tachyon-section-order-warning__actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
    align-self: center;
    flex-wrap: wrap;
}

.tachyon-section-order-warning__btn--primary {
    border-color: rgba(217, 119, 6, 0.58);
    background: rgba(217, 119, 6, 0.2);
}

.tachyon-section-order-warning__btn--primary:hover:not([disabled]) {
    border-color: rgba(217, 119, 6, 0.78);
    background: rgba(217, 119, 6, 0.3);
}

.tachyon-section-order-warning__btn[disabled] {
    opacity: 0.6;
    cursor: wait;
}

@media (max-width: 640px) {
    .tachyon-section-order-warning__actions {
        margin-left: 25px;
    }
}

.tachyon-temp-override-pill {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 11.5px;
    font-weight: 600;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    line-height: 1.3;
    border: 1px solid var(--warn-border);
    background: var(--warn-soft);
    color: var(--warn);
}

.tachyon-temp-override-banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 12px;
    margin-bottom: 10px;
    border-radius: var(--r-xs, 6px);
    border: 1px solid var(--warn-border);
    background: var(--warn-soft);
    color: var(--warn);
    font-size: 12px;
    font-weight: 500;
}

.tachyon-temp-override-banner__info {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
}

html[data-tachyon-theme-scheme="light"] body #maincontent .tachyon-temp-override-pill__revert,
[id^="cbi-${TACHYON_CBI_PREFIX}"] .btn.tachyon-temp-override-pill__revert,
.tachyon-section-inspector-modal .btn.tachyon-temp-override-pill__revert {
    width: auto !important;
    min-width: 0 !important;
    min-height: 20px !important;
    height: auto !important;
    padding: 1px 8px !important;
    font-size: 11px !important;
    font-weight: 600 !important;
    line-height: 1.2 !important;
    border-radius: 999px !important;
}

.tachyon-kpi-card__sub,
.tachyon-kpi-card__value,
.tachyon-kpi-strip__sub,
.tachyon-kpi-strip__val,
.tachyon-kpi-telemetry__sub,
.tachyon-kpi-telemetry__val,
.tachyon-kpi-minimal-counters__sub,
.tachyon-kpi-minimal-counters__val,
.tachyon-kpi-stat-pill__value,
.tachyon-routing-bento-card__metric,
[data-row-metric="session-total"] {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-variant-numeric: tabular-nums;
}

/* ── Laconic Adblock Dashboard Widget ──────────────────────────────────── */
.tachyon-adblock-slot {
    min-width: 0;
}

.tachyon-adblock-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
    border-radius: var(--radius-lg, 14px);
    background: var(--card-bg, rgba(255, 255, 255, 0.03));
    border: 1px solid var(--border, rgba(255, 255, 255, 0.08));
}

.tachyon-adblock-card.is-minimal {
    gap: 6px;
    padding: 10px 14px;
}

.tachyon-adblock-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
}

.tachyon-adblock-title-wrap {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
}

.tachyon-adblock-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 7px;
    background: rgba(148, 163, 184, 0.14);
    color: var(--text-muted, #94a3b8);
    flex-shrink: 0;
}

.tachyon-adblock-icon.is-active {
    background: rgba(239, 68, 68, 0.14);
    color: #ef4444;
}

.tachyon-adblock-title {
    font-size: 13px;
    font-weight: 600;
    color: var(--text-primary, inherit);
    white-space: nowrap;
}

.tachyon-adblock-badge {
    font-size: 11px;
    font-weight: 500;
    padding: 1px 7px;
    border-radius: 999px;
    background: rgba(148, 163, 184, 0.14);
    color: var(--text-muted, #94a3b8);
}

.tachyon-adblock-badge.is-active {
    background: rgba(34, 197, 94, 0.14);
    color: #22c55e;
}

.tachyon-adblock-pill-total {
    font-size: 16px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    color: #ef4444;
}

.tachyon-adblock-actions {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
}

.tachyon-adblock-periods {
    display: inline-flex;
    align-items: center;
    padding: 2px;
    border-radius: 8px;
    background: rgba(148, 163, 184, 0.1);
    gap: 2px;
}

.tachyon-adblock-period-btn {
    border: none !important;
    background: transparent !important;
    color: var(--text-muted, #94a3b8) !important;
    font-size: 11px !important;
    font-weight: 500 !important;
    padding: 2px 7px !important;
    border-radius: 6px !important;
    cursor: pointer;
    min-height: 0 !important;
    height: auto !important;
    line-height: 1.3 !important;
}

.tachyon-adblock-period-btn.is-active {
    background: var(--card-bg, rgba(255, 255, 255, 0.12)) !important;
    color: var(--text-primary, #f8fafc) !important;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.18);
}

.tachyon-adblock-icon-btn,
.tachyon-adblock-link-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border, rgba(255, 255, 255, 0.1)) !important;
    background: transparent !important;
    color: var(--text-muted, #94a3b8) !important;
    border-radius: 7px !important;
    padding: 3px 7px !important;
    font-size: 11px !important;
    font-weight: 500 !important;
    min-height: 0 !important;
    height: auto !important;
    line-height: 1.3 !important;
    cursor: pointer;
    transition: color 0.15s ease, border-color 0.15s ease;
}

.tachyon-adblock-icon-btn:hover,
.tachyon-adblock-link-btn:hover {
    color: var(--text-primary, inherit) !important;
    border-color: var(--accent, #3b82f6) !important;
}

.tachyon-adblock-metrics {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
}

.tachyon-adblock-metric {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 8px 10px;
    border-radius: 10px;
    background: rgba(148, 163, 184, 0.06);
    border: 1px solid rgba(148, 163, 184, 0.08);
    min-width: 0;
}

.tachyon-adblock-metric__val {
    font-size: 17px;
    font-weight: 700;
    line-height: 1.2;
    font-variant-numeric: tabular-nums;
    color: var(--text-primary, inherit);
}

.tachyon-adblock-metric__val.is-accent {
    color: #ef4444;
}

.tachyon-adblock-metric__lbl {
    font-size: 11px;
    color: var(--text-muted, #94a3b8);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon-adblock-foot {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--text-muted, #94a3b8);
    padding-top: 2px;
    min-width: 0;
}

.tachyon-adblock-foot__dom {
    font-family: var(--mono, monospace);
    color: var(--text-primary, inherit);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    flex: 1 1 auto;
    min-width: 0;
}

.tachyon-adblock-foot__cnt {
    font-variant-numeric: tabular-nums;
    color: #ef4444;
    flex-shrink: 0;
}

.tachyon-adblock-list {
    display: flex;
    flex-direction: column;
    gap: 7px;
}

.tachyon-adblock-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
}

.tachyon-adblock-row__top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 12px;
    min-width: 0;
}

.tachyon-adblock-row__name {
    font-family: var(--mono, monospace);
    color: var(--text-primary, inherit);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
}

.tachyon-adblock-row__meta {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
}

.tachyon-adblock-row__src {
    font-size: 10px;
    color: var(--text-muted, #94a3b8);
    max-width: 110px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}

.tachyon-adblock-row__cnt {
    font-variant-numeric: tabular-nums;
    color: var(--text-primary, inherit);
}

.tachyon-adblock-bar {
    height: 4px;
    border-radius: 999px;
    background: rgba(148, 163, 184, 0.14);
    overflow: hidden;
}

.tachyon-adblock-bar__fill {
    height: 100%;
    border-radius: 999px;
    background: linear-gradient(90deg, #ef4444, #f97316);
}

.tachyon-adblock-empty {
    font-size: 12px;
    color: var(--text-muted, #94a3b8);
    padding: 4px 0;
}

.tachyon-adblock-minimal-sub {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    font-size: 11px;
    color: var(--text-muted, #94a3b8);
    min-width: 0;
}

.tachyon-adblock-minimal-top {
    font-family: var(--mono, monospace);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
}

`;
