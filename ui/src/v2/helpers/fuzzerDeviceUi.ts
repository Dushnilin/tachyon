// @ts-nocheck
/* eslint-disable */
import type { Tachyon } from '../tachyon/types';

export interface SelectedLanDeviceForFuzzer {
  ip: string;
  mac: string;
  name: string;
  inferredProfile: string;
}

export const FALLBACK_DEVICE_PROFILES: readonly Tachyon.FuzzerDeviceProfile[] =
  [
    {
      id: 'auto',
      name: 'Общий / Авто (все устройства)',
      name_en: 'Auto / All Devices',
      quic_policy: 'optional',
      description:
        'Универсальный профиль: проверка Web TLS + потоковый CDN + опциональный QUIC/HTTP3',
    },
    {
      id: 'desktop',
      name: 'ПК / Браузер (Chrome, Firefox, macOS/Linux)',
      name_en: 'Desktop / Browser',
      quic_policy: 'preferred',
      description:
        'Приоритет гибридным стратегиям и сегментации крупных TLS ClientHello',
    },
    {
      id: 'mobile_android',
      name: 'Android (телефон / планшет)',
      name_en: 'Android Mobile',
      quic_policy: 'required',
      description:
        'Упор на мобильный клиент YouTube: TLS + YouTube API + проверка QUIC UDP 443',
    },
    {
      id: 'mobile_ios',
      name: 'iPhone / iPad (iOS)',
      name_en: 'iPhone / iPad (iOS)',
      quic_policy: 'preferred',
      description:
        'Оптимизация под iOS и чистую TCP-сегментацию без агрессивных OOB-флагов',
    },
    {
      id: 'smart_tv',
      name: 'Smart TV (LG WebOS, Samsung Tizen, Android TV, Apple TV)',
      name_en: 'Smart TV',
      quic_policy: 'disabled',
      description:
        'Без UDP/QUIC (для стабильного буфера на ТВ), упор на потоковый CDN и ClientHello',
    },
    {
      id: 'console',
      name: 'Игровые консоли (PS5, Xbox, Switch)',
      name_en: 'Game Consoles',
      quic_policy: 'disabled',
      description:
        'Без сложных OOB/MD5-флагов, надёжный TCP-handshake для консольных плееров',
    },
  ];

export function inferDeviceProfileFromClient(hint: {
  hostname?: string;
  mac?: string;
}): string {
  const s = `${hint.hostname || ''} ${hint.mac || ''}`.toLowerCase();
  if (
    /tizen|webos|bravia|hisense|philips|smart[-_ ]?tv|android[-_ ]?tv|apple[-_ ]?tv|mi[-_ ]?box|shield|chromecast|roku|lg[-_ ]?tv|samsung[-_ ]?tv|\btv\b/.test(
      s,
    )
  ) {
    return 'smart_tv';
  }
  if (/ps4|ps5|playstation|xbox|nintendo|switch|steamdeck/.test(s)) {
    return 'console';
  }
  if (/iphone|ipad|ipod|\bios\b|macbook|imac/.test(s)) {
    return /macbook|imac/.test(s) ? 'desktop' : 'mobile_ios';
  }
  if (
    /android|pixel|redmi|xiaomi|poco|oneplus|realme|honor|huawei|galaxy[-_ ]?(s|a|m|z|tab)|samsung/.test(
      s,
    )
  ) {
    return 'mobile_android';
  }
  if (
    /desktop|laptop|pc|workstation|win10|win11|windows|ubuntu|linux/.test(s)
  ) {
    return 'desktop';
  }
  return 'auto';
}

export function buildDeviceLabelForFuzzer(
  devices: SelectedLanDeviceForFuzzer[],
  profileId: string,
): string {
  if (devices.length === 1) {
    return devices[0].name || devices[0].ip || devices[0].mac || profileId;
  }
  if (devices.length > 1) {
    const first = devices[0].name || devices[0].ip;
    return `${first} +${devices.length - 1}`;
  }
  return profileId || 'device';
}

export function resolveEffectiveDeviceProfile(
  selectedProfile: string,
  devices: SelectedLanDeviceForFuzzer[],
): string {
  if (selectedProfile && selectedProfile !== 'auto') {
    return selectedProfile;
  }
  const counts = new Map<string, number>();
  for (const dev of devices) {
    const p = dev.inferredProfile;
    if (!p || p === 'auto') continue;
    counts.set(p, (counts.get(p) || 0) + 1);
  }
  let best = 'auto';
  let bestCount = 0;
  counts.forEach((cnt, prof) => {
    if (cnt > bestCount) {
      best = prof;
      bestCount = cnt;
    }
  });
  return best;
}

export function buildFuzzerApplyDevicePayload(params: {
  args: string;
  selectedProfile: string;
  selectedDevices: SelectedLanDeviceForFuzzer[];
  target: string;
  baseSectionId?: string;
  strategyName?: string;
}): Tachyon.FuzzerApplyDevicePayload {
  const effectiveProfile = resolveEffectiveDeviceProfile(
    params.selectedProfile,
    params.selectedDevices,
  );
  const sourceIps = Array.from(
    new Set(
      params.selectedDevices
        .map((d) => d.ip.trim())
        .filter((v) => v.length > 0),
    ),
  );
  const sourceMacs = Array.from(
    new Set(
      params.selectedDevices
        .map((d) => d.mac.trim())
        .filter((v) => v.length > 0),
    ),
  );
  return {
    args: params.args,
    device_profile: effectiveProfile,
    device_label: buildDeviceLabelForFuzzer(
      params.selectedDevices,
      effectiveProfile,
    ),
    source_ips: sourceIps,
    source_macs: sourceMacs,
    target: params.target,
    base_section_id: params.baseSectionId || '',
    strategy_name: params.strategyName || '',
  };
}
