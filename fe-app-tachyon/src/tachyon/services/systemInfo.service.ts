import { TachyonShellMethods } from '../methods';
import type { Tachyon } from '../types';
import { logger } from './logger.service';
import { store, StoreType } from './store.service';

const UNKNOWN_SYSTEM_INFO: StoreType['diagnosticsSystemInfo'] = {
  loading: false,
  loaded: false,
  providerInfoLoaded: false,
  tachyon_version: _('unknown'),
  tachyon_commit_sha: '',
  tachyon_latest_version: _('unknown'),
  luci_app_version: _('unknown'),
  tachyon_core_version: _('unknown'),
  tachyon_core_fptn: 0,
  tachyon_core_tailscale: 1,
  tachyon_core_cert_pin: 1,
  tachyon_core_repo_url: '',
  warp_scanner_installed: 0,
  warp_scanner_version: '',
  server_inbounds_enabled_count: -1,
  openwrt_version: _('unknown'),
  device_model: _('unknown'),
};

let systemInfoPromise: Promise<StoreType['diagnosticsSystemInfo']> | null =
  null;
let latestSystemInfoRequestId = 0;

function hasLoadedSystemInfo() {
  const systemInfo = store.get().diagnosticsSystemInfo;

  return Boolean(systemInfo.loaded) && !systemInfo.loading;
}

export async function ensureSystemInfo({
  force = false,
  silent = false,
}: {
  force?: boolean;
  silent?: boolean;
} = {}) {
  if (!force && hasLoadedSystemInfo()) {
    return store.get().diagnosticsSystemInfo;
  }

  if (systemInfoPromise && !force) {
    return systemInfoPromise;
  }

  const requestId = ++latestSystemInfoRequestId;
  const currentSystemInfo = store.get().diagnosticsSystemInfo;

  if (!silent) {
    store.set({
      diagnosticsSystemInfo: {
        ...currentSystemInfo,
        loading: true,
      },
    });
  }

  const promise = (async () => {
    try {
      const systemInfo = await TachyonShellMethods.getSystemInfo();

      if (requestId !== latestSystemInfoRequestId) {
        return store.get().diagnosticsSystemInfo;
      }

      if (systemInfo.success) {
        const rawData =
          systemInfo.data as StoreType['diagnosticsSystemInfo'] & {
            capabilities?: Tachyon.EditionCapabilities;
          };
        const nextSystemInfo: StoreType['diagnosticsSystemInfo'] = {
          ...UNKNOWN_SYSTEM_INFO,
          ...rawData,
          server_inbounds_enabled_count:
            rawData.server_inbounds_enabled_count ??
            currentSystemInfo.server_inbounds_enabled_count,
          loading: false,
          loaded: true,
          providerInfoLoaded: true,
          edition_capabilities:
            rawData.capabilities ||
            rawData.edition_capabilities ||
            currentSystemInfo.edition_capabilities,
        };

        store.set({
          diagnosticsSystemInfo: nextSystemInfo,
        });

        return nextSystemInfo;
      }
    } catch (error) {
      logger.error('[SYSTEM_INFO]', 'ensureSystemInfo failed', error);
    }

    if (requestId === latestSystemInfoRequestId) {
      const latestSystemInfo = store.get().diagnosticsSystemInfo;

      if (latestSystemInfo.loaded) {
        if (latestSystemInfo.loading) {
          const nextSystemInfo = { ...latestSystemInfo, loading: false };
          store.set({ diagnosticsSystemInfo: nextSystemInfo });
          return nextSystemInfo;
        }
        return latestSystemInfo;
      }

      if (silent) {
        if (latestSystemInfo.loading) {
          const nextSystemInfo = { ...latestSystemInfo, loading: false };

          store.set({
            diagnosticsSystemInfo: nextSystemInfo,
          });

          return nextSystemInfo;
        }

        return latestSystemInfo;
      }

      const nextSystemInfo = {
        ...UNKNOWN_SYSTEM_INFO,
        ...latestSystemInfo,
        loading: false,
        loaded: false,
      };

      store.set({
        diagnosticsSystemInfo: nextSystemInfo,
      });

      return nextSystemInfo;
    }

    return store.get().diagnosticsSystemInfo;
  })();

  systemInfoPromise = promise;

  try {
    return await promise;
  } finally {
    if (systemInfoPromise === promise) {
      systemInfoPromise = null;
    }
  }
}
