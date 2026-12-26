// @ts-nocheck
/* eslint-disable */
const DEFAULT_FACTORY_ROUTER_NAME = 'openwrt tachyon';

function cleanRouterName(raw: unknown): string {
  if (typeof raw !== 'string') {
    return '';
  }
  const trimmed = raw.trim();
  if (!trimmed || trimmed.toLowerCase() === DEFAULT_FACTORY_ROUTER_NAME) {
    return '';
  }
  return trimmed;
}

export function resolveCustomRouterName(
  sysInfo?: { router_name?: string | null } | null,
  settingsRouterName?: unknown,
  telegramRouterName?: unknown,
): string {
  return (
    cleanRouterName(settingsRouterName) ||
    cleanRouterName(sysInfo?.router_name) ||
    cleanRouterName(telegramRouterName) ||
    ''
  );
}

export function formatPanelDocumentTitle(
  routerName: string,
  sectionLabel?: string,
  fallbackTitle = 'Tachyon',
): string {
  const cleanName = cleanRouterName(routerName);
  if (!cleanName) {
    return fallbackTitle || 'Tachyon';
  }
  const cleanSection =
    typeof sectionLabel === 'string' ? sectionLabel.trim() : '';
  return cleanSection
    ? `${cleanName} · ${cleanSection} — Tachyon`
    : `${cleanName} — Tachyon`;
}
