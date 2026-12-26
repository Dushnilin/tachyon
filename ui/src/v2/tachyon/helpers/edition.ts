// @ts-nocheck
/* eslint-disable */
import { store } from '../services/store.service';
import type { Tachyon } from '../types';

export const FULL_EDITION_CAPABILITIES: Tachyon.EditionCapabilities = {
  edition: 'full',
  server_inbounds: true,
  tg_bot: true,
  ai_doctor: true,
  mcp: true,
  parental: true,
  adguard_hosts: true,
  fuzzer: true,
  smart_detect: true,
  switch_history: true,
  config_history: true,
  monitoring_full: true,
  warp_auto: true,
};

export const LIGHT_EDITION_CAPABILITIES: Tachyon.EditionCapabilities = {
  edition: 'light',
  server_inbounds: false,
  tg_bot: false,
  ai_doctor: false,
  mcp: false,
  parental: false,
  adguard_hosts: false,
  fuzzer: false,
  smart_detect: false,
  switch_history: false,
  config_history: false,
  monitoring_full: false,
  warp_auto: false,
};

export function normalizeEditionName(raw?: string | null): Tachyon.EditionName {
  return String(raw || '')
    .trim()
    .toLowerCase() === 'light'
    ? 'light'
    : 'full';
}

export function getBuildEdition(): Tachyon.EditionName {
  if (typeof __TACHYON_EDITION__ === 'string') {
    return normalizeEditionName(__TACHYON_EDITION__);
  }
  return 'full';
}

export function getRuntimeEdition(): Tachyon.EditionName {
  const sysInfo = store.get()?.diagnosticsSystemInfo;
  if (sysInfo?.tachyon_edition) {
    return normalizeEditionName(sysInfo.tachyon_edition);
  }
  if (sysInfo?.edition_capabilities?.edition) {
    return normalizeEditionName(sysInfo.edition_capabilities.edition);
  }
  return getBuildEdition();
}

export function isLightEdition(): boolean {
  return getRuntimeEdition() === 'light';
}

export function getEditionCapabilities(): Tachyon.EditionCapabilities {
  const sysInfo = store.get()?.diagnosticsSystemInfo;
  if (sysInfo?.edition_capabilities) {
    return sysInfo.edition_capabilities;
  }
  return getRuntimeEdition() === 'light'
    ? LIGHT_EDITION_CAPABILITIES
    : FULL_EDITION_CAPABILITIES;
}

export function hasEditionFeature(
  feature: Tachyon.EditionFeatureKey,
  explicitCaps?: Partial<Tachyon.EditionCapabilities> | null,
): boolean {
  const caps = explicitCaps || getEditionCapabilities();
  const value = caps?.[feature];
  if (typeof value === 'boolean') {
    return value;
  }
  return !isLightEdition();
}

export function isTabAllowedInEdition(
  tabId: string,
  explicitCaps?: Partial<Tachyon.EditionCapabilities> | null,
): boolean {
  switch (tabId) {
    case 'server':
      return hasEditionFeature('server_inbounds', explicitCaps);
    case 'profile':
    case 'schedule':
    case 'guest_mode':
      return hasEditionFeature('parental', explicitCaps);
    case 'telegram':
      return hasEditionFeature('tg_bot', explicitCaps);
    default:
      return true;
  }
}
