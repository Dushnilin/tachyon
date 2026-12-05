import { onMount, preserveScrollForPage } from '../../../helpers';
import { copyToClipboard } from '../../../helpers/copyToClipboard';
import { normalizeCompiledVersion } from '../../../helpers/normalizeCompiledVersion';
import { capSetSize } from '../../helpers/capCollectionSize';
import { showToast } from '../../../helpers/showToast';
import {
  renderDownloadIcon24,
  renderFileTextIcon14,
  renderMoreHorizontalIcon,
  renderRefreshCwIcon,
  renderRotateCcwIcon24,
  renderXIcon24,
} from '../../../icons';
import { renderButton } from '../../../partials';
import { normalizeEditionName } from '../../helpers/edition';
import { tr } from '../../helpers/i18n';
import { getComponentActionKey } from '../../helpers/getComponentActionKey';
import type { UpdatesActionKey } from '../../helpers/getComponentActionKey';
import { isTransientRpcError } from '../../helpers/isTransientRpcError';
import { isActiveLuciTab } from '../../helpers/isActiveLuciTab';
import { shouldShowLoadingForRestoredAction } from '../../helpers/restoredActionLoading';
import { formatCoreVersion } from '../../helpers/coreVersion';
import {
  isNoOpInstallResult,
  shouldApplyCompletedComponentActionResult,
} from './componentActionCompletion';
import {
  shouldPreserveCompletedCheckResultOnNextMount,
  shouldExposeCheckResults,
  shouldRefreshComponentStateBeforeRender,
  shouldRefreshRuntimeStateAfterMount,
  shouldResetCheckResultsOnMount,
} from './checkResultLifecycle';
import { getReleaseForNotes } from './releaseNotes';
import { describeSameReleaseBuild } from './sameReleaseBuild';
import { createVersionPickerCache } from './versionPickerCache';
import {
  confirmReinstallAction,
  shouldConfirmComponentAction,
} from './reinstallConfirm';
import { renderEditionCard } from './editionCard';
import {
  refreshSafeUpdateStatus,
  renderSafeUpdateBanner,
} from './safeUpdateBanner';
import { TachyonShellMethods } from '../../methods';
import {
  logger,
  markUiActionOwned,
  setLocalComponentAction,
  shouldNotifyOwnedUiAction,
  store,
  StoreType,
} from '../../services';
import { ensureSystemInfo } from '../../services/systemInfo.service';
import {
  getCachedRuntimeUiState,
  refreshRuntimeUiState,
  subscribeRuntimeUiState,
} from '../../services/runtimeUiState.service';
import { Tachyon } from '../../types';
import {
  getActiveProgressModalController,
  setActiveProgressModalJobId,
  showUpdateProgressModal,
} from './partials/renderUpdateProgressModal';
import {
  loadHandledJobsFromSession,
  safeReloadPage,
  saveHandledJobToSession,
} from './sessionJobs';
import {
  getCheckToastMessage,
  getErrorMessage,
  getExpectedLatestVersionForAction as getExpectedLatestVersionHelper,
  isComponentActionAlreadyRunningError,
  type UpdateStatus,
} from './notifications';
import { computeSystemInfoMutation } from './mutations';
import {
  COMPONENT_REPO_URLS,
  getCheckAction,
  getComponentBackupVersion as getComponentBackupVersionHelper,
  getComponentCardTitle,
  getComponentCurrentVersion as getComponentCurrentVersionHelper,
  getComponentInstallKey,
  getInstallAction,
  getRollbackAction,
  type ComponentActionButton,
  type ComponentCard,
} from './cardDefinitions';

function getComponentCurrentVersion(
  component: Tachyon.ComponentName,
): string | undefined {
  const fromSys = getComponentCurrentVersionHelper(
    component,
    store.get().diagnosticsSystemInfo,
  );
  if (fromSys && fromSys !== 'not installed') {
    return fromSys;
  }
  const cachedCurr = store.get().updatesChecks[component]?.current_version;
  if (cachedCurr && cachedCurr !== 'not installed') {
    return cachedCurr;
  }
  return fromSys;
}

let updatesLifecycleRegistered = false;
let updatesControllerInitialized = false;
let updatesMounted = false;
let updatesMountId = 0;
let pageUnloading = false;
let preserveCheckResultsOnNextMount = false;
let componentUpdateCheckCacheResolved = false;
let componentUpdateCheckCacheSnapshot: Tachyon.ComponentUpdateCheckCache | null =
  null;
let componentUpdateCheckCachePromise: Promise<Tachyon.ComponentUpdateCheckCache> | null =
  null;
let componentActionStateUnsubscribe: (() => void) | null = null;
let componentActionStateRefreshPromise: Promise<void> | null = null;
const followedComponentJobs = new Set<string>();
const handledComponentJobs = new Set<string>();

type UpdateChannelValue = 'auto' | 'stable' | 'beta';

let activeVersionPickerComponent: Tachyon.ComponentName | null = null;
let versionPickerPage = 1;
let versionPickerLoading = false;
let versionPickerError: string | null = null;
let versionPickerReleases: Tachyon.ComponentRelease[] = [];
let versionPickerModalBody: HTMLElement | null = null;
let checkingAllUpdates = false;
let updatingChannel = false;
let openMenuComponent: Tachyon.ComponentName | null = null;
let activeUpdateChannel: UpdateChannelValue | null = null;
let lastKnownUpdateChannel: UpdateChannelValue | null = null;
const autoCheckedChannelsInSession = new Set<string>();
const versionPickerReleasesCache = createVersionPickerCache();

function normalizeUpdateChannel(raw: unknown): UpdateChannelValue {
  const val = String(raw ?? '')
    .trim()
    .toLowerCase();
  if (val === 'stable') {
    return 'stable';
  }
  if (val === 'beta' || val === 'rc' || val === 'prerelease') {
    return 'beta';
  }
  return 'auto';
}

function getClientUci(): {
  get?: (pkg: string, sec: string, opt: string) => unknown;
  set?: (pkg: string, sec: string, opt: string, val: string) => unknown;
} | null {
  const g = globalThis as {
    uci?: {
      get?: (pkg: string, sec: string, opt: string) => unknown;
      set?: (pkg: string, sec: string, opt: string, val: string) => unknown;
    };
    L?: {
      uci?: {
        get?: (pkg: string, sec: string, opt: string) => unknown;
        set?: (pkg: string, sec: string, opt: string, val: string) => unknown;
      };
    };
  };
  return g.uci || g.L?.uci || null;
}

function getActiveUpdateChannel(): UpdateChannelValue {
  if (activeUpdateChannel) {
    return activeUpdateChannel;
  }
  const fromSys = store.get().diagnosticsSystemInfo.component_update_channel;
  if (fromSys) {
    return normalizeUpdateChannel(fromSys);
  }
  const fromCache = componentUpdateCheckCacheSnapshot?.update_channel;
  if (fromCache) {
    return normalizeUpdateChannel(fromCache);
  }
  try {
    const clientUci = getClientUci();
    const fromUci = clientUci?.get?.(
      'tachyon',
      'settings',
      'component_update_channel',
    );
    if (fromUci !== undefined && fromUci !== null && String(fromUci).trim()) {
      return normalizeUpdateChannel(fromUci);
    }
  } catch {
    // ignore missing client UCI
  }
  return 'auto';
}

function getPrereleaseTagLabel(
  version: string | undefined,
  prerelease?: boolean,
): string | null {
  const raw = String(version || '').trim();
  const dashIdx = raw.indexOf('-');
  if (dashIdx !== -1) {
    const pre = raw.slice(dashIdx + 1).toLowerCase();
    if (pre.includes('rc')) {
      return 'RC';
    }
    if (pre.includes('beta')) {
      return 'Beta';
    }
    if (pre.includes('alpha')) {
      return 'Alpha';
    }
    return 'Pre';
  }
  return prerelease ? 'Pre' : null;
}

function renderUpdateChannelSelect(
  mode: 'header' | 'picker',
): HTMLSelectElement {
  const currentChannel = getActiveUpdateChannel();
  const options: Array<{ value: UpdateChannelValue; label: string }> =
    mode === 'header'
      ? [
          { value: 'auto', label: tr('Канал: Авто', 'Channel: Auto') },
          {
            value: 'stable',
            label: tr('Канал: Стабильные', 'Channel: Stable'),
          },
          {
            value: 'beta',
            label: tr('Канал: Beta и RC', 'Channel: Beta & RC'),
          },
        ]
      : [
          {
            value: 'auto',
            label: tr(
              'Авто (по текущей сборке)',
              'Auto (match installed build)',
            ),
          },
          {
            value: 'stable',
            label: tr('Только стабильные', 'Stable releases only'),
          },
          {
            value: 'beta',
            label: tr('Beta и RC (предрелизные)', 'Beta and RC (pre-releases)'),
          },
        ];

  const select = E(
    'select',
    {
      class:
        mode === 'header'
          ? 'cbi-input-select tachyon_updates-channel-select'
          : 'cbi-input-select tachyon-version-picker__channel-select',
      'aria-label': tr('Канал обновлений', 'Update channel'),
      title: tr('Канал обновлений', 'Update channel'),
      disabled: updatingChannel || isAnyActionLoading() || undefined,
      change: (e: Event) => {
        const target = e.target as HTMLSelectElement | null;
        if (!target) {
          return;
        }
        const next = normalizeUpdateChannel(target.value);
        void handleUpdateChannelChange(next);
      },
    },
    options.map((opt) =>
      E(
        'option',
        {
          value: opt.value,
          selected: opt.value === currentChannel || undefined,
        },
        opt.label,
      ),
    ),
  ) as HTMLSelectElement;
  select.value = currentChannel;
  return select;
}

async function handleUpdateChannelChange(nextChannel: UpdateChannelValue) {
  if (updatingChannel || nextChannel === getActiveUpdateChannel()) {
    return;
  }
  updatingChannel = true;
  const prevChannel = activeUpdateChannel;
  activeUpdateChannel = nextChannel;
  renderUpdatesComponents();
  refreshVersionPickerModalContent();

  try {
    const res = await TachyonShellMethods.componentActionStart(
      'tachyon',
      'set_update_channel',
      nextChannel,
    );
    if (!res.success) {
      throw new Error(
        res.error || tr('Не удалось сменить канал', 'Failed to switch channel'),
      );
    }

    lastKnownUpdateChannel = nextChannel;
    componentUpdateCheckCacheSnapshot = null;
    versionPickerReleasesCache.invalidate();
    store.reset(['updatesChecks']);
    const curSys = store.get().diagnosticsSystemInfo;
    store.set({
      diagnosticsSystemInfo: {
        ...curSys,
        component_update_channel: nextChannel,
      },
    });
    try {
      getClientUci()?.set?.(
        'tachyon',
        'settings',
        'component_update_channel',
        nextChannel,
      );
    } catch {
      // ignore if UCI section not loaded on this view
    }

    if (activeVersionPickerComponent && versionPickerModalBody) {
      void loadVersionPickerReleases(activeVersionPickerComponent, 1);
    }
    if (!isAnyActionLoading()) {
      void checkAllUpdates();
    }
  } catch (error) {
    activeUpdateChannel = prevChannel;
    showToast(
      getErrorMessage(
        error,
        tr(
          'Не удалось сменить канал обновлений',
          'Failed to switch update channel',
        ),
      ),
      'error',
    );
  } finally {
    updatingChannel = false;
    renderUpdatesComponents();
    refreshVersionPickerModalContent();
  }
}

for (const savedJob of loadHandledJobsFromSession()) {
  handledComponentJobs.add(savedJob);
  followedComponentJobs.add(savedJob);
}
capSetSize(handledComponentJobs);

if (typeof window !== 'undefined') {
  window.addEventListener('pagehide', () => {
    pageUnloading = true;
  });
  window.addEventListener('pageshow', () => {
    pageUnloading = false;
  });
}

function isNotInstalled(version: string | undefined) {
  return !version || version === 'not installed';
}

function shouldShowInstallAfterCheck(component: Tachyon.ComponentName) {
  const status = getVisibleCheckResult(component)?.status;

  return status === 'outdated' || status === 'outdated_same_release';
}

function getVisibleCheckResult(component: Tachyon.ComponentName) {
  if (
    !shouldExposeCheckResults({
      mounted: updatesMounted,
      cacheResolved: componentUpdateCheckCacheResolved,
    })
  ) {
    return null;
  }

  return store.get().updatesChecks[component];
}

function getLatestVersion(component: Tachyon.ComponentName) {
  const checkResult = getVisibleCheckResult(component);

  if (!checkResult || !shouldShowInstallAfterCheck(component)) {
    return undefined;
  }

  return checkResult.latest_version || undefined;
}

function getGitHubReleaseUrl(component: Tachyon.ComponentName) {
  const checkResult = getVisibleCheckResult(component);

  if (
    !checkResult ||
    !shouldShowInstallAfterCheck(component) ||
    !checkResult.release_url
  ) {
    return undefined;
  }

  return checkResult.release_url;
}

function isAnyActionLoading() {
  return (
    checkingAllUpdates ||
    Object.values(store.get().updatesActions).some((item) => item.loading)
  );
}

function isSystemInfoLoading() {
  return store.get().diagnosticsSystemInfo.loading;
}

function setActionLoading(
  action: UpdatesActionKey,
  loading: boolean,
  local = false,
) {
  if (local || !loading) {
    setLocalComponentAction(action, loading && local);
  }

  const updatesActions = store.get().updatesActions;

  store.set({
    updatesActions: {
      ...updatesActions,
      [action]: { loading },
    },
  });
}

function beginComponentAction(button: ComponentActionButton) {
  if (isAnyActionLoading()) {
    showToast(_('Another component action is already running'), 'error');
    return false;
  }

  setActionLoading(button.key, true, true);
  return true;
}

function setCheckResult(
  component: Tachyon.ComponentName,
  status: UpdateStatus,
  latestVersion: string,
  releaseUrl: string = '',
  currentSha: string = '',
  latestSha: string = '',
  releaseNotes: string = '',
  currentVersion: string = '',
  prerelease?: boolean,
) {
  const updatesChecks = store.get().updatesChecks;
  const existingCurrent = updatesChecks[component]?.current_version || '';

  store.set({
    updatesChecks: {
      ...updatesChecks,
      [component]: {
        status,
        latest_version: latestVersion,
        ...(currentVersion || existingCurrent
          ? { current_version: currentVersion || existingCurrent }
          : {}),
        release_url: releaseUrl,
        ...(releaseNotes ? { release_notes: releaseNotes } : {}),
        ...(prerelease !== undefined ? { prerelease } : {}),
        ...(currentSha ? { current_sha: currentSha } : {}),
        ...(latestSha ? { latest_sha: latestSha } : {}),
      },
    },
  });
}

function resetCheckResult(component: Tachyon.ComponentName) {
  setCheckResult(component, null, '');
}

function applyCachedCheckResults(results: Tachyon.ComponentActionResult[]) {
  results.forEach((result) => {
    const status = result.status || null;

    if (
      status === 'latest' ||
      status === 'outdated' ||
      status === 'dev' ||
      status === 'outdated_same_release'
    ) {
      setCheckResult(
        result.component,
        status,
        result.latest_version || '',
        result.release_url || '',
        result.current_sha || '',
        result.latest_sha || '',
        result.release_notes || '',
        result.current_version || '',
        result.prerelease,
      );
    }
  });
}

function loadComponentUpdateCheckCache({ force = false } = {}) {
  if (!force && componentUpdateCheckCacheSnapshot) {
    return Promise.resolve(componentUpdateCheckCacheSnapshot);
  }

  if (componentUpdateCheckCachePromise) {
    return componentUpdateCheckCachePromise;
  }

  const promise = TachyonShellMethods.componentUpdateCheckCache()
    .then((response) =>
      response.success
        ? response.data
        : ({
            enabled: false,
            results: [],
          } satisfies Tachyon.ComponentUpdateCheckCache),
    )
    .then((cache) => {
      componentUpdateCheckCacheSnapshot = cache;
      return cache;
    })
    .finally(() => {
      if (componentUpdateCheckCachePromise === promise) {
        componentUpdateCheckCachePromise = null;
      }
    });

  componentUpdateCheckCachePromise = promise;
  return promise;
}

async function ackComponentActionJob(jobId: string) {
  try {
    const response = await TachyonShellMethods.uiActionAck('component', jobId);

    if (!response.success) {
      logger.debug('[UPDATES]', 'component action ack failed', response.error);
    }
  } catch (error) {
    logger.debug('[UPDATES]', 'component action ack failed', error);
  }
}

function getExpectedLatestVersionForAction(button: ComponentActionButton) {
  return getExpectedLatestVersionHelper(button, store.get().updatesChecks);
}

async function refreshSystemInfoAfterMutation() {
  await ensureSystemInfo({ force: true, silent: true });
}

const RELOAD_POLL_INTERVAL_MS = 1000;
const RELOAD_POLL_MAX_WAIT_MS = 30000;

async function waitForTachyonResponsive() {
  const deadline = Date.now() + RELOAD_POLL_MAX_WAIT_MS;
  while (Date.now() < deadline) {
    try {
      const response = await TachyonShellMethods.getUiState();
      if (response.success) {
        return true;
      }
    } catch {
      // Backend is restarting — keep polling until it answers again.
    }
    await new Promise((resolve) =>
      setTimeout(resolve, RELOAD_POLL_INTERVAL_MS),
    );
  }
  return false;
}

function reloadPageAfterTachyonUpdate(jobId?: string) {
  if (jobId) {
    saveHandledJobToSession(jobId);
  }
  // Reload only after the restarted backend actually answers get_ui_state:
  // a fixed delay either reloaded too early (tab hung on stale component
  // action state) or wasted seconds on fast routers.
  void waitForTachyonResponsive().finally(() => {
    void safeReloadPage();
  });
}

function patchSystemInfoAfterMutation(result: Tachyon.ComponentActionResult) {
  const { nextSystemInfo } = computeSystemInfoMutation(
    store.get().diagnosticsSystemInfo,
    result,
  );

  store.set({
    diagnosticsSystemInfo: nextSystemInfo,
  });
}

async function applyCompletedComponentAction({
  key,
  result,
  notify,
  silent = false,
}: {
  key: UpdatesActionKey;
  result: Tachyon.ComponentActionResult;
  notify: boolean;
  silent?: boolean;
}) {
  const modalController = getActiveProgressModalController();

  if (result.action === 'check_update') {
    setActionLoading(key, false);
    versionPickerReleasesCache.invalidate(result.component);
    componentUpdateCheckCacheSnapshot = null;
    if (
      activeVersionPickerComponent === result.component &&
      versionPickerModalBody &&
      !versionPickerLoading
    ) {
      void loadVersionPickerReleases(result.component, versionPickerPage);
    }

    if (!shouldApplyCompletedComponentActionResult(result, notify)) {
      if (!silent) {
        modalController?.completeSuccess(_('Check completed!'));
      }
      return;
    }

    if (
      shouldPreserveCompletedCheckResultOnNextMount({
        action: result.action,
        mounted: updatesMounted,
      })
    ) {
      preserveCheckResultsOnNextMount = true;
    }

    const status = result.status || null;
    const hasUpdate =
      status === 'outdated' || status === 'outdated_same_release';

    if (
      status === 'latest' ||
      status === 'outdated' ||
      status === 'dev' ||
      status === 'outdated_same_release'
    ) {
      setCheckResult(
        result.component,
        status,
        result.latest_version || '',
        result.release_url || '',
        result.current_sha || '',
        result.latest_sha || '',
        result.release_notes || '',
        result.current_version || '',
        result.prerelease,
      );
      if (!silent) {
        modalController?.updateVersions({
          currentVersion:
            result.current_version ||
            getComponentCurrentVersion(result.component),
          targetVersion: result.latest_version || '',
          currentSha: result.current_sha || '',
          targetSha: result.latest_sha || '',
        });
      }
    }

    const currVerForToast =
      result.current_version || getComponentCurrentVersion(result.component);
    const toastMsg = getCheckToastMessage(
      status,
      currVerForToast,
      result.latest_version || '',
    );

    if (notify && !silent) {
      showToast(toastMsg, 'success');
    }

    if (!silent) {
      if (hasUpdate) {
        const installButton = getComponentInstallAction(result.component);
        modalController?.completeSuccess(toastMsg, {
          autoCloseMs: 0,
          installText: installButton.text,
          onInstall: () => {
            void handleComponentAction(installButton);
          },
        });
      } else {
        modalController?.completeSuccess(toastMsg);
      }
    }
    return;
  }

  if (isNoOpInstallResult(result)) {
    versionPickerReleasesCache.invalidate(result.component);
    componentUpdateCheckCacheSnapshot = null;
    const nextStatus = result.status === 'dev' ? 'dev' : 'latest';
    setCheckResult(
      result.component,
      nextStatus,
      result.latest_version || '',
      result.release_url || '',
      result.current_sha || '',
      result.latest_sha || '',
      result.release_notes || '',
      result.current_version || '',
    );
    modalController?.updateVersions({
      currentVersion:
        result.current_version || getComponentCurrentVersion(result.component),
      targetVersion: result.latest_version || '',
      currentSha: result.current_sha || '',
      targetSha: result.latest_sha || '',
    });
    patchSystemInfoAfterMutation(result);
    setActionLoading(key, false);

    const noOpMsg =
      result.message ||
      getCheckToastMessage(
        nextStatus,
        result.current_version || getComponentCurrentVersion(result.component),
        result.latest_version || '',
      );
    if (notify) {
      showToast(noOpMsg, 'success');
    }
    modalController?.completeSuccess(noOpMsg);
    return;
  }

  if (
    result.action === 'install' ||
    result.action === 'reinstall' ||
    result.action.startsWith('install_')
  ) {
    setCheckResult(
      result.component,
      'latest',
      result.latest_version || '',
      result.release_url || '',
      result.current_sha || '',
      result.latest_sha || '',
      result.release_notes || '',
      result.current_version || '',
    );
  } else {
    resetCheckResult(result.component);
  }

  versionPickerReleasesCache.invalidate(result.component);
  componentUpdateCheckCacheSnapshot = null;
  patchSystemInfoAfterMutation(result);
  setActionLoading(key, false);

  if (
    result.component === 'tachyon' &&
    (result.action === 'install' ||
      result.action === 'reinstall' ||
      result.action === 'install_version')
  ) {
    const tachyonSuccessMsg =
      result.action === 'install_version'
        ? _('Tachyon updated to') + ' ' + (result.latest_version || '')
        : _('Tachyon has been installed');

    if (notify) {
      showToast(tachyonSuccessMsg, 'success', 1200);
      if (modalController) {
        modalController.completeSuccess(tachyonSuccessMsg, {
          reloadPage: true,
        });
      } else {
        reloadPageAfterTachyonUpdate(result.job_id);
      }
    } else {
      modalController?.completeSuccess(tachyonSuccessMsg);
    }
    return;
  }

  if (notify && result.message) {
    showToast(result.message, 'success');
  }
  modalController?.completeSuccess(result.message);

  void refreshSystemInfoAfterMutation();
}

async function completeComponentActionJob(
  key: UpdatesActionKey,
  jobId: string,
  response: Tachyon.MethodResponse<Tachyon.ComponentActionResult>,
  opts?: { silent?: boolean },
): Promise<boolean> {
  if (pageUnloading) {
    setActionLoading(key, false);
    return false;
  }

  const alreadyHandled = handledComponentJobs.has(jobId);

  if (alreadyHandled) {
    setActionLoading(key, false);
    return true;
  }

  const shouldNotify = shouldNotifyOwnedUiAction('component', jobId);
  const modalController = getActiveProgressModalController();

  if (!response.success || !response.data.success) {
    const message = response.success
      ? response.data.message || _('Failed to execute')
      : response.error || _('Failed to execute');

    if (isTransientRpcError(message)) {
      setActionLoading(key, false);
      await refreshComponentActionState();
      if (
        modalController &&
        getActiveProgressModalController() === modalController &&
        !followedComponentJobs.has(jobId) &&
        !handledComponentJobs.has(jobId)
      ) {
        const matchedState =
          getCachedRuntimeUiState()?.actions?.component?.find(
            (item) => item.job_id === jobId,
          );
        if (matchedState && !matchedState.running) {
          return await completeComponentActionJob(
            key,
            jobId,
            {
              success: true,
              data: matchedState,
            },
            opts,
          );
        }
        if (key === 'tachyonInstall' || key === 'tachyonReinstall') {
          const statusRes = await TachyonShellMethods.componentActionStatus(
            jobId,
          ).catch(() => null);
          if (statusRes?.success && !statusRes.data.running) {
            return await completeComponentActionJob(
              key,
              jobId,
              statusRes,
              opts,
            );
          }
        }
        modalController.completeError(message);
      }
      return false;
    }

    handledComponentJobs.add(jobId);
    capSetSize(handledComponentJobs);
    saveHandledJobToSession(jobId);
    setActionLoading(key, false);
    if (shouldNotify && !opts?.silent) {
      showToast(message, 'error');
    }
    modalController?.completeError(message);
    await ackComponentActionJob(jobId);
    return false;
  }

  handledComponentJobs.add(jobId);
  capSetSize(handledComponentJobs);
  saveHandledJobToSession(jobId);
  await ackComponentActionJob(jobId);
  await applyCompletedComponentAction({
    key,
    result: response.data,
    notify: shouldNotify,
    silent: opts?.silent,
  });
  return true;
}

async function followComponentActionState(
  state: Tachyon.ComponentActionResult,
) {
  const jobId = state.job_id;
  const key = getComponentActionKey(state.component, state.action);

  if (
    !jobId ||
    !key ||
    followedComponentJobs.has(jobId) ||
    handledComponentJobs.has(jobId)
  ) {
    return;
  }

  followedComponentJobs.add(jobId);
  if (shouldShowLoadingForRestoredAction(state)) {
    setActionLoading(key, true);
    if (!getActiveProgressModalController()) {
      setActiveProgressModalJobId(jobId);
      showUpdateProgressModal({
        component: state.component,
        action: state.action,
        componentTitle: getComponentCardTitle(state.component),
        currentVersion: state.current_version,
        targetVersion: state.latest_version,
      });
    }
    getActiveProgressModalController()?.startLogTracking(jobId);
  }

  try {
    const response = state.running
      ? await TachyonShellMethods.waitComponentActionJob(
          jobId,
          state.component,
          state.action,
          state.latest_version || undefined,
          (phase: string, message?: string) => {
            getActiveProgressModalController()?.updatePhase(phase, message);
          },
        )
      : ({
          success: true,
          data: state,
        } as Tachyon.MethodSuccessResponse<Tachyon.ComponentActionResult>);

    await completeComponentActionJob(key, jobId, response);
  } catch (error) {
    logger.error('[UPDATES]', 'followComponentActionState failed', error);
    if (!pageUnloading) {
      const message = getErrorMessage(error, _('Failed to execute'));

      setActionLoading(key, false);
      if (!isTransientRpcError(message)) {
        showToast(message, 'error');
        getActiveProgressModalController()?.completeError(message);
      }
    }
  } finally {
    followedComponentJobs.delete(jobId);
  }
}

async function followAlreadyRunningComponentAction(
  button: ComponentActionButton,
) {
  const uiState = await refreshRuntimeUiState({ force: true });

  if (!uiState) {
    return false;
  }

  let state = uiState.actions.component.find(
    (item) =>
      item.running &&
      item.component === button.component &&
      item.action === button.action &&
      (!item.job_id || !handledComponentJobs.has(item.job_id)),
  );

  if (!state) {
    state = uiState.actions.component.find(
      (item) =>
        item.running &&
        item.component === button.component &&
        (!item.job_id || !handledComponentJobs.has(item.job_id)),
    );
  }

  if (!state) {
    return false;
  }

  if (state.job_id) {
    markUiActionOwned('component', state.job_id);
  }
  await followComponentActionState(state);
  return true;
}

function handleComponentUiState(uiState: Tachyon.UiState) {
  for (const state of uiState.actions.component || []) {
    const jobId = state.job_id;
    if (!jobId) {
      continue;
    }

    if (handledComponentJobs.has(jobId) || followedComponentJobs.has(jobId)) {
      continue;
    }

    if (state.running) {
      void followComponentActionState(state);
    } else {
      handledComponentJobs.add(jobId);
      capSetSize(handledComponentJobs);
      saveHandledJobToSession(jobId);
      void ackComponentActionJob(jobId);
    }
  }
}

async function refreshComponentActionState() {
  if (componentActionStateRefreshPromise) {
    return componentActionStateRefreshPromise;
  }

  componentActionStateRefreshPromise = (async () => {
    if (!updatesMounted) {
      return;
    }

    const state = await refreshRuntimeUiState({ force: true });

    if (!state) {
      return;
    }

    handleComponentUiState(state);
  })().finally(() => {
    componentActionStateRefreshPromise = null;
  });

  return componentActionStateRefreshPromise;
}

function startComponentActionStateWatcher() {
  if (componentActionStateUnsubscribe) {
    return;
  }

  componentActionStateUnsubscribe = subscribeRuntimeUiState((uiState) => {
    if (updatesMounted) {
      handleComponentUiState(uiState);
    }
  });
}

function stopComponentActionStateWatcher() {
  if (!componentActionStateUnsubscribe) {
    return;
  }

  componentActionStateUnsubscribe();
  componentActionStateUnsubscribe = null;
}

async function handleComponentAction(
  button: ComponentActionButton,
): Promise<boolean> {
  if (!beginComponentAction(button)) {
    return false;
  }

  const cardTitle = getComponentCardTitle(button.component);
  const currentVersion = getComponentCurrentVersion(button.component);
  const targetVersion = getExpectedLatestVersionForAction(button);
  const checkResult = getVisibleCheckResult(button.component);
  const currentSha = checkResult?.current_sha;
  const targetSha = checkResult?.latest_sha;

  let modalController = getActiveProgressModalController();
  if (!modalController) {
    modalController = showUpdateProgressModal({
      component: button.component,
      action: button.action,
      componentTitle: cardTitle,
      currentVersion,
      targetVersion,
      currentSha,
      targetSha,
    });
  }

  let jobId = '';
  let ownsJobFollow = false;

  try {
    const startResponse = await TachyonShellMethods.componentActionStart(
      button.component,
      button.action,
      button.targetVersion,
    );

    if (!startResponse.success) {
      if (isComponentActionAlreadyRunningError(startResponse.error)) {
        if (await followAlreadyRunningComponentAction(button)) {
          setActionLoading(button.key, false);
          return true;
        }
        await new Promise((resolve) => setTimeout(resolve, 800));
        if (await followAlreadyRunningComponentAction(button)) {
          setActionLoading(button.key, false);
          return true;
        }
        setActionLoading(button.key, false);
        modalController.completeError(
          _('Another component action is already running'),
        );
        await refreshComponentActionState();
        return false;
      }

      if (isTransientRpcError(startResponse.error)) {
        if (await followAlreadyRunningComponentAction(button)) {
          setActionLoading(button.key, false);
          return true;
        }
        await new Promise((resolve) => setTimeout(resolve, 800));
        if (await followAlreadyRunningComponentAction(button)) {
          setActionLoading(button.key, false);
          return true;
        }
        setActionLoading(button.key, false);
        modalController.completeError(
          startResponse.error || _('Transient connection error'),
        );
        await refreshComponentActionState();
        return false;
      }

      throw new Error(startResponse.error);
    }

    jobId = startResponse.data.job_id;
    if (followedComponentJobs.has(jobId) || handledComponentJobs.has(jobId)) {
      setActionLoading(button.key, false);
      return true;
    }

    followedComponentJobs.add(jobId);
    ownsJobFollow = true;
    setActiveProgressModalJobId(jobId);
    markUiActionOwned('component', jobId);
    modalController.startLogTracking(jobId);

    const response = await TachyonShellMethods.waitComponentActionJob(
      jobId,
      button.component,
      button.action,
      getExpectedLatestVersionForAction(button),
      (phase: string, message?: string) => {
        modalController.updatePhase(phase, message);
      },
    );

    return await completeComponentActionJob(button.key, jobId, response);
  } catch (error) {
    logger.error('[UPDATES]', 'handleComponentAction failed', error);
    if (!pageUnloading) {
      const message = getErrorMessage(error, _('Failed to execute'));

      setActionLoading(button.key, false);
      if (!isTransientRpcError(message)) {
        showToast(message, 'error');
      }
      modalController.completeError(message);
      void refreshComponentActionState();
    }
    return false;
  } finally {
    if (ownsJobFollow) {
      followedComponentJobs.delete(jobId);
    }
  }
}

async function runSilentCheckForComponent(
  component: Tachyon.ComponentName,
  showSingleToast = false,
): Promise<{
  success: boolean;
  status?: UpdateStatus;
  latestVersion?: string;
  error?: string;
}> {
  const key: UpdatesActionKey =
    component === 'tachyon'
      ? 'tachyonCheck'
      : component === 'warp-scanner'
        ? 'warpScannerCheck'
        : 'tachyonCoreCheck';
  const prevLoading = store.get().updatesActions[key]?.loading;
  if (prevLoading) {
    return {
      success: false,
      error: _('Another component action is already running'),
    };
  }

  setActionLoading(key, true, true);
  let jobId = '';
  let ownsJobFollow = false;

  try {
    const startResponse = await TachyonShellMethods.componentActionStart(
      component,
      'check_update',
    );
    if (!startResponse.success) {
      setActionLoading(key, false);
      const errMsg = startResponse.error || _('Failed to execute');
      if (showSingleToast) {
        showToast(errMsg, 'error');
      }
      return { success: false, error: errMsg };
    }

    jobId = startResponse.data.job_id;
    followedComponentJobs.add(jobId);
    ownsJobFollow = true;
    markUiActionOwned('component', jobId);

    const response = await TachyonShellMethods.waitComponentActionJob(
      jobId,
      component,
      'check_update',
    );

    const ok = await completeComponentActionJob(key, jobId, response, {
      silent: !showSingleToast,
    });

    if (!ok) {
      const errMsg = response.success
        ? response.data.message || _('Failed to execute')
        : response.error || _('Failed to execute');
      return { success: false, error: errMsg };
    }

    const resultData = response.success ? response.data : null;
    return {
      success: true,
      status: resultData?.status || null,
      latestVersion: resultData?.latest_version || '',
    };
  } catch (error) {
    const message = getErrorMessage(error, _('Failed to execute'));
    setActionLoading(key, false);
    if (showSingleToast && !isTransientRpcError(message)) {
      showToast(message, 'error');
    }
    return { success: false, error: message };
  } finally {
    if (ownsJobFollow) {
      followedComponentJobs.delete(jobId);
    }
  }
}

async function checkAllUpdates() {
  if (isAnyActionLoading()) {
    return;
  }

  checkingAllUpdates = true;
  openMenuComponent = null;
  renderUpdatesComponents();

  try {
    const targets: Tachyon.ComponentName[] = ['tachyon'];
    const sys = store.get().diagnosticsSystemInfo;
    if (!isNotInstalled(sys.tachyon_core_version)) {
      targets.push('tachyon-core');
    }
    if (!isNotInstalled(getComponentCurrentVersion('warp-scanner'))) {
      targets.push('warp-scanner');
    }

    const updatesFound: string[] = [];
    const errors: string[] = [];

    for (const component of targets) {
      const res = await runSilentCheckForComponent(component, false);
      if (!res.success) {
        if (res.error) {
          errors.push(`${getComponentCardTitle(component)}: ${res.error}`);
        }
        continue;
      }
      if (res.status === 'outdated') {
        const label = res.latestVersion
          ? `${getComponentCardTitle(component)} ${res.latestVersion}`
          : getComponentCardTitle(component);
        updatesFound.push(label);
      } else if (res.status === 'outdated_same_release') {
        updatesFound.push(getComponentCardTitle(component));
      }
    }

    if (errors.length > 0 && updatesFound.length === 0) {
      showToast(errors.join('; '), 'error');
    } else if (updatesFound.length > 0) {
      showToast(
        `${tr('Доступно обновление:', 'Updates available:')} ${updatesFound.join(', ')}`,
        'info',
      );
    } else {
      showToast(
        tr('Все компоненты актуальны', 'All components are up to date'),
        'success',
      );
    }
  } finally {
    checkingAllUpdates = false;
    renderUpdatesComponents();
  }
}

async function updateAllOutdated() {
  if (isAnyActionLoading()) {
    return;
  }
  openMenuComponent = null;
  const coreOk = await handleComponentAction(
    getComponentInstallAction('tachyon-core'),
  );
  if (coreOk) {
    await handleComponentAction(getComponentInstallAction('tachyon'));
  }
}

function getComponentInstallAction(
  component: Tachyon.ComponentName,
): ComponentActionButton {
  const currVer = getComponentCurrentVersion(component);
  const isInstalled = !isNotInstalled(currVer);
  const key = getComponentInstallKey(component);
  const latestVer = getLatestVersion(component);
  return getInstallAction(component, key, isInstalled, currVer, latestVer);
}

function getInstalledUpdateActions(
  component: Tachyon.ComponentName,
  checkKey: UpdatesActionKey,
  installKey: UpdatesActionKey,
  installed = true,
) {
  if (!installed) {
    return [];
  }

  const currVer = getComponentCurrentVersion(component);
  const latestVer = getLatestVersion(component);
  return [
    getCheckAction(component, checkKey),
    getInstallAction(component, installKey, true, currVer, latestVer),
  ];
}

function getComponentBackupVersion(component: Tachyon.ComponentName): string {
  return getComponentBackupVersionHelper(
    component,
    store.get().diagnosticsSystemInfo,
  );
}

function getComponentCards(): ComponentCard[] {
  const systemInfo = store.get().diagnosticsSystemInfo;
  const systemInfoLoading = isSystemInfoLoading();
  const tachyonCoreInstalled = !isNotInstalled(systemInfo.tachyon_core_version);

  const tachyonActions = [
    ...getInstalledUpdateActions('tachyon', 'tachyonCheck', 'tachyonInstall'),
    {
      key: 'tachyonReinstall' as const,
      text: _('Reinstall'),
      icon: renderRotateCcwIcon24,
      component: 'tachyon' as const,
      action: 'reinstall' as const,
    },
  ];
  const normVer = (raw: string | undefined): string =>
    `${raw || ''}`.trim().replace(/^v/i, '');
  const tachyonBackup = getComponentBackupVersion('tachyon');
  if (
    tachyonBackup &&
    normVer(tachyonBackup) !== normVer(systemInfo.tachyon_version)
  ) {
    tachyonActions.push(
      getRollbackAction('tachyon', 'tachyonRollback', tachyonBackup),
    );
  }
  const tachyonCoreActions = getInstalledUpdateActions(
    'tachyon-core',
    'tachyonCoreCheck',
    'tachyonCoreInstall',
    tachyonCoreInstalled,
  );
  if (tachyonCoreInstalled) {
    tachyonCoreActions.push({
      key: 'tachyonCoreReinstall' as const,
      text: _('Reinstall'),
      icon: renderRotateCcwIcon24,
      component: 'tachyon-core' as const,
      action: 'reinstall' as const,
    });
  }

  const tachyonCoreBackup = getComponentBackupVersion('tachyon-core');
  if (
    tachyonCoreBackup &&
    tachyonCoreInstalled &&
    normVer(tachyonCoreBackup) !== normVer(systemInfo.tachyon_core_version)
  ) {
    tachyonCoreActions.push(
      getRollbackAction(
        'tachyon-core',
        'tachyonCoreRollback',
        tachyonCoreBackup,
      ),
    );
  }

  const cachedVersionOrLoading = (component: Tachyon.ComponentName) => {
    const check = getVisibleCheckResult(component);
    if (check?.current_version && check.current_version !== 'not installed') {
      return check.current_version;
    }
    return _('Loading...');
  };

  const warpScannerInstalled = !isNotInstalled(
    systemInfo.warp_scanner_installed === 1
      ? systemInfo.warp_scanner_version
      : 'not installed',
  );
  const warpScannerActions = getInstalledUpdateActions(
    'warp-scanner',
    'warpScannerCheck',
    'warpScannerInstall',
    warpScannerInstalled,
  );
  if (warpScannerInstalled) {
    warpScannerActions.push(
      {
        key: 'warpScannerReinstall' as const,
        text: _('Reinstall'),
        icon: renderRotateCcwIcon24,
        component: 'warp-scanner' as const,
        action: 'reinstall' as const,
      },
      {
        key: 'warpScannerRemove' as const,
        text: _('Remove'),
        icon: renderXIcon24,
        component: 'warp-scanner' as const,
        action: 'remove' as const,
      },
    );
  }

  const cards: ComponentCard[] = [
    {
      component: 'tachyon',
      column: 0,
      title: 'Tachyon',
      version: systemInfoLoading
        ? cachedVersionOrLoading('tachyon')
        : normalizeCompiledVersion(
            systemInfo.tachyon_version,
            systemInfo.tachyon_commit_sha,
          ),
      latestVersion: getLatestVersion('tachyon'),
      releaseUrl: getGitHubReleaseUrl('tachyon'),
      repoUrl: COMPONENT_REPO_URLS.tachyon,
      actions: tachyonActions,
      supportsVersions: true,
    },
    {
      component: 'tachyon-core',
      column: 0,
      title: 'Tachyon Core',
      version: systemInfoLoading
        ? cachedVersionOrLoading('tachyon-core')
        : formatCoreVersion(systemInfo.tachyon_core_version),
      latestVersion: getLatestVersion('tachyon-core'),
      releaseUrl: getGitHubReleaseUrl('tachyon-core'),
      repoUrl:
        systemInfo.tachyon_core_repo_url || COMPONENT_REPO_URLS['tachyon-core'],
      actions: tachyonCoreActions,
      supportsVersions: true,
    },
    {
      component: 'warp-scanner',
      column: 1,
      title: 'WARP Scanner',
      version: systemInfoLoading
        ? cachedVersionOrLoading('warp-scanner')
        : formatCoreVersion(systemInfo.warp_scanner_version || 'not installed'),
      latestVersion: getLatestVersion('warp-scanner'),
      releaseUrl: getGitHubReleaseUrl('warp-scanner'),
      repoUrl: COMPONENT_REPO_URLS['warp-scanner'],
      actions: warpScannerActions,
      supportsVersions: true,
    },
  ];

  return cards;
}

function refreshVersionPickerModalContent() {
  if (!versionPickerModalBody || !activeVersionPickerComponent) {
    return;
  }
  if (
    typeof document !== 'undefined' &&
    !document.body.contains(versionPickerModalBody)
  ) {
    versionPickerModalBody = null;
    activeVersionPickerComponent = null;
    return;
  }
  versionPickerModalBody.replaceChildren(
    renderVersionPickerDropdown(activeVersionPickerComponent),
  );
}

async function openVersionPickerModal(component: Tachyon.ComponentName) {
  openMenuComponent = null;
  activeVersionPickerComponent = component;
  versionPickerPage = 1;
  versionPickerError = null;
  versionPickerModalBody = E('div', {
    class: 'tachyon-version-picker-modal-host',
  });

  ui.showModal(
    `${getComponentCardTitle(component)} — ${_('Versions')}`,
    versionPickerModalBody,
  );
  await loadVersionPickerReleases(component, 1);
}

async function loadVersionPickerReleases(
  component: Tachyon.ComponentName,
  page: number,
) {
  versionPickerError = null;
  versionPickerPage = page;
  const channel = getActiveUpdateChannel();

  const cachedReleases = versionPickerReleasesCache.get(
    component,
    page,
    Date.now(),
    channel,
  );
  if (cachedReleases) {
    versionPickerReleases = cachedReleases;
    versionPickerLoading = false;
    refreshVersionPickerModalContent();
    return;
  }

  versionPickerLoading = true;
  versionPickerReleases = [];
  refreshVersionPickerModalContent();

  try {
    const response = await TachyonShellMethods.componentListReleases(
      component,
      5,
      page,
    );

    if (
      activeVersionPickerComponent !== component ||
      versionPickerPage !== page
    ) {
      return;
    }

    if (!response.success) {
      versionPickerError = response.error || _('No versions found');
      versionPickerReleases = [];
    } else if (!response.data || response.data.length === 0) {
      versionPickerError =
        page > 1 ? _('No more versions found') : _('No versions found');
      versionPickerReleases = [];
    } else {
      versionPickerReleases = response.data;
      versionPickerReleasesCache.set(
        component,
        page,
        response.data,
        Date.now(),
        channel,
      );
      versionPickerError = null;
    }
  } catch (_error) {
    if (
      activeVersionPickerComponent !== component ||
      versionPickerPage !== page
    ) {
      return;
    }
    versionPickerError = _('Failed to load versions');
    versionPickerReleases = [];
  } finally {
    if (
      activeVersionPickerComponent === component &&
      versionPickerPage === page
    ) {
      versionPickerLoading = false;
      refreshVersionPickerModalContent();
    }
  }
}

async function handleInstallVersion(
  component: Tachyon.ComponentName,
  tag: string,
) {
  activeVersionPickerComponent = null;
  versionPickerModalBody = null;
  ui.hideModal();
  renderUpdatesComponents();

  const key = getComponentInstallKey(component);
  const button: ComponentActionButton = {
    key,
    text: _('Install'),
    icon: renderDownloadIcon24,
    component,
    action: 'install_version',
    targetVersion: tag,
  };
  await handleComponentAction(button);
}

function renderInlineReleaseMarkdown(text: string): Node[] {
  const nodes: Node[] = [];
  const tokenRegex =
    /(\*\*([^*]+)\*\*|`([^`]+)`|\[([^\]]+)\]\((https?:\/\/[^\s)]+)\))/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;

  while ((match = tokenRegex.exec(text)) !== null) {
    if (match.index > lastIndex) {
      nodes.push(document.createTextNode(text.slice(lastIndex, match.index)));
    }
    if (match[2] !== undefined) {
      nodes.push(E('strong', {}, match[2]));
    } else if (match[3] !== undefined) {
      nodes.push(
        E(
          'code',
          {
            style:
              'padding: 1px 5px; border-radius: 4px; background: rgba(128,128,128,0.16); font-family: monospace; font-size: 0.92em;',
          },
          match[3],
        ),
      );
    } else if (match[4] !== undefined && match[5] !== undefined) {
      nodes.push(
        E(
          'a',
          {
            href: match[5],
            target: '_blank',
            rel: 'noopener noreferrer',
          },
          match[4],
        ),
      );
    }
    lastIndex = tokenRegex.lastIndex;
  }

  if (lastIndex < text.length) {
    nodes.push(document.createTextNode(text.slice(lastIndex)));
  }

  return nodes.length > 0 ? nodes : [document.createTextNode(text)];
}

function renderFormattedReleaseNotes(container: HTMLElement, rawText: string) {
  container.innerHTML = '';
  const normalized = String(rawText || '')
    .replace(/\r\n/g, '\n')
    .trim();
  if (!normalized) {
    container.appendChild(
      E(
        'div',
        { style: 'opacity: 0.75;' },
        _('No release description available.'),
      ),
    );
    return;
  }

  const lines = normalized.split('\n');
  let listItems: HTMLElement[] = [];
  let inCodeBlock = false;
  let codeLines: string[] = [];

  const flushList = () => {
    if (listItems.length > 0) {
      container.appendChild(
        E(
          'ul',
          {
            style:
              'margin: 4px 0 10px 18px; padding: 0; display: flex; flex-direction: column; gap: 4px;',
          },
          listItems,
        ),
      );
      listItems = [];
    }
  };

  const flushCodeBlock = () => {
    if (codeLines.length > 0) {
      container.appendChild(
        E(
          'pre',
          {
            style:
              'margin: 6px 0 10px; padding: 8px 10px; border-radius: 6px; background: rgba(0,0,0,0.2); overflow-x: auto; font-family: monospace; font-size: 12px; white-space: pre-wrap; word-break: break-word;',
          },
          codeLines.join('\n'),
        ),
      );
      codeLines = [];
    }
  };

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();

    if (trimmed.startsWith('```')) {
      flushList();
      if (inCodeBlock) {
        flushCodeBlock();
        inCodeBlock = false;
      } else {
        inCodeBlock = true;
      }
      continue;
    }

    if (inCodeBlock) {
      codeLines.push(rawLine);
      continue;
    }

    if (!trimmed) {
      flushList();
      continue;
    }

    if (/^(-{3,}|\*{3,})$/.test(trimmed)) {
      flushList();
      container.appendChild(
        E('hr', {
          style:
            'border: none; border-top: 1px solid rgba(128,128,128,0.25); margin: 8px 0;',
        }),
      );
      continue;
    }

    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      flushList();
      const level = headingMatch[1]!.length;
      const fontSize = level === 1 ? '15px' : level === 2 ? '14px' : '13px';
      container.appendChild(
        E(
          'div',
          {
            style: `font-weight: 600; font-size: ${fontSize}; margin: 10px 0 4px;`,
          },
          renderInlineReleaseMarkdown(headingMatch[2]!),
        ),
      );
      continue;
    }

    const bulletMatch = trimmed.match(/^(?:[-*•]|\d+\.)\s+(.+)$/);
    if (bulletMatch) {
      listItems.push(
        E(
          'li',
          { style: 'line-height: 1.45;' },
          renderInlineReleaseMarkdown(bulletMatch[1]!),
        ) as HTMLElement,
      );
      continue;
    }

    flushList();
    container.appendChild(
      E(
        'div',
        { style: 'margin: 4px 0; line-height: 1.45;' },
        renderInlineReleaseMarkdown(trimmed),
      ),
    );
  }

  flushList();
  flushCodeBlock();
}

async function openReleaseNotesModal(opts: {
  component: Tachyon.ComponentName;
  title: string;
  version?: string;
  notes?: string;
  releaseUrl?: string;
}) {
  let currentNotes = (opts.notes || '').trim();
  const isTruncatedNotes = currentNotes.endsWith('\n...');
  let currentVersion = (opts.version || '').trim();

  const versionBadgeEl = E(
    'span',
    { class: 'tachyon-update-modal__version-badge' },
    currentVersion || _('Latest release'),
  );

  const headerEl = E('div', { class: 'tachyon-update-modal__header' }, [
    E('div', { class: 'tachyon-update-modal__header-info' }, [
      E('b', { class: 'tachyon-update-modal__component-name' }, opts.title),
      versionBadgeEl,
    ]),
  ]);

  const notesContainerEl = E(
    'div',
    {
      class: 'tachyon-update-modal__log',
      style:
        'white-space: normal; word-break: break-word; font-family: inherit; font-size: 13px; line-height: 1.45; max-height: 60vh; overflow-y: auto; padding: 12px 14px;',
    },
    [],
  ) as HTMLElement;

  if (currentNotes && !isTruncatedNotes) {
    renderFormattedReleaseNotes(notesContainerEl, currentNotes);
  } else {
    notesContainerEl.textContent = _('Loading release description...');
  }

  const logPanelEl = E('div', { class: 'tachyon-update-modal__log-panel' }, [
    E('div', { class: 'tachyon-update-modal__log-header' }, [
      E('b', {}, _("What's new?")),
      renderButton({
        classNames: ['cbi-button-action', 'tachyon-update-modal__log-copy'],
        text: _('Copy'),
        onClick: () =>
          copyToClipboard(currentNotes || notesContainerEl.textContent || ''),
      }),
    ]),
    notesContainerEl,
  ]);

  const actionsContainer = E(
    'div',
    {
      class: 'tachyon-update-modal__actions',
      style:
        'display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap;',
    },
    [
      renderButton({
        classNames: ['cbi-button-neutral'],
        text: _('Close'),
        icon: renderXIcon24,
        onClick: () => ui.hideModal(),
      }),
    ],
  ) as HTMLElement;

  const modalBodyEl = E('div', { class: 'tachyon-update-modal__body' }, [
    headerEl,
    logPanelEl,
    actionsContainer,
  ]) as HTMLElement;

  ui.showModal(`${_("What's new?")}: ${opts.title}`, modalBodyEl);

  if (!currentNotes || isTruncatedNotes) {
    try {
      const matched = await getReleaseForNotes(
        opts.component,
        currentVersion,
        opts.releaseUrl,
      );
      currentNotes = matched?.body?.trim() || currentNotes;
      if (!currentVersion && matched?.tag) {
        currentVersion = matched.tag;
        versionBadgeEl.textContent = currentVersion;
      }
      if (currentNotes) {
        renderFormattedReleaseNotes(notesContainerEl, currentNotes);
      } else {
        notesContainerEl.textContent = _('Failed to load release description.');
      }
    } catch {
      if (currentNotes) {
        renderFormattedReleaseNotes(notesContainerEl, currentNotes);
      } else {
        notesContainerEl.textContent = _('Failed to load release description.');
      }
    }
  }
}

function renderWhatsNewIconButton(opts: {
  component: Tachyon.ComponentName;
  title: string;
  version?: string;
  notes?: string;
  releaseUrl?: string;
}): HTMLElement {
  return E(
    'button',
    {
      type: 'button',
      class: 'tachyon_updates-page__component__repo-link',
      title: _("What's new?"),
      'aria-label': _("What's new?"),
      click: (e: Event) => {
        e.preventDefault();
        void openReleaseNotesModal(opts);
      },
    },
    renderFileTextIcon14(),
  ) as HTMLElement;
}

function formatReleasePublishedDate(published?: string): string {
  const raw = String(published || '').trim();
  if (!raw) return '';
  const match = raw.match(/^(\d{4}-\d{2}-\d{2})/);
  return match ? match[1]! : raw;
}

const customVersionInputValues: Partial<Record<Tachyon.ComponentName, string>> =
  {};

function renderVersionPickerDropdown(
  component: Tachyon.ComponentName,
): HTMLElement {
  const container = E('div', { class: 'tachyon-version-picker' });

  const channelRow = E(
    'div',
    { class: 'tachyon-version-picker__channel-row' },
    [
      E(
        'span',
        { class: 'tachyon-version-picker__channel-label' },
        tr('Канал:', 'Channel:'),
      ),
      renderUpdateChannelSelect('picker'),
    ],
  );
  container.appendChild(channelRow);

  // Custom version manual tag input row
  const customInput = E('input', {
    type: 'text',
    class: 'cbi-input-text tachyon-version-picker__custom-input',
    placeholder: _('Custom tag (e.g. v1.2.3)'),
    id: `tachyon-version-picker-custom-${component}`,
    value: customVersionInputValues[component] || '',
  }) as HTMLInputElement;
  customInput.value = customVersionInputValues[component] || '';
  customInput.addEventListener('input', () => {
    customVersionInputValues[component] = customInput.value;
  });

  const customInstallBtn = renderButton({
    text: _('Install'),
    loading: false,
    disabled: isAnyActionLoading(),
    onClick: () => {
      const tag = customInput.value?.trim();
      if (tag) {
        void handleInstallVersion(component, tag);
      }
    },
  });

  customInput.addEventListener('keydown', (e: KeyboardEvent) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      const tag = customInput.value?.trim();
      if (tag) {
        void handleInstallVersion(component, tag);
      }
    }
  });

  const customRow = E('div', { class: 'tachyon-version-picker__custom' }, [
    customInput,
    customInstallBtn,
  ]);
  container.appendChild(customRow);

  if (versionPickerLoading) {
    container.appendChild(
      E(
        'div',
        { class: 'tachyon-version-picker__loading' },
        _('Loading versions...'),
      ),
    );
  } else if (versionPickerError) {
    container.appendChild(
      E('div', { class: 'tachyon-version-picker__error' }, versionPickerError),
    );
  } else if (versionPickerReleases.length === 0) {
    container.appendChild(
      E(
        'div',
        { class: 'tachyon-version-picker__empty' },
        _('No versions found'),
      ),
    );
  } else {
    const list = E('div', { class: 'tachyon-version-picker__list' });
    for (const release of versionPickerReleases) {
      const children: Node[] = [
        E('span', { class: 'tachyon-version-picker__tag' }, release.tag),
      ];
      if (release.published) {
        children.push(
          E(
            'span',
            {
              class: 'tachyon-version-picker__date',
              title: release.published,
            },
            formatReleasePublishedDate(release.published),
          ),
        );
      }
      if (release.prerelease) {
        children.push(
          E(
            'span',
            { class: 'tachyon-version-picker__prerelease' },
            _('pre-release'),
          ),
        );
      }
      children.push(
        E('span', { class: 'tachyon-version-picker__actions' }, [
          renderWhatsNewIconButton({
            component,
            title: getComponentCardTitle(component),
            version: release.tag,
            notes: release.body,
            releaseUrl: release.release_url,
          }),
          renderButton({
            text: _('Install'),
            loading: false,
            disabled: isAnyActionLoading(),
            onClick: () => void handleInstallVersion(component, release.tag),
          }),
        ]),
      );
      list.appendChild(
        E('div', { class: 'tachyon-version-picker__item' }, children),
      );
    }
    container.appendChild(list);
  }

  // Pagination bar
  const hasReleasesOrNext = versionPickerReleases.length >= 5;
  const paginationRow = E(
    'div',
    { class: 'tachyon-version-picker__pagination' },
    [
      renderButton({
        text: '← ' + _('Previous'),
        loading: false,
        disabled: versionPickerLoading || versionPickerPage <= 1,
        onClick: () => {
          if (versionPickerPage > 1) {
            void loadVersionPickerReleases(component, versionPickerPage - 1);
          }
        },
      }),
      E(
        'span',
        { class: 'tachyon-version-picker__page-num' },
        `${_('Page')} ${versionPickerPage}`,
      ),
      renderButton({
        text: _('Next') + ' →',
        loading: false,
        disabled: versionPickerLoading || !hasReleasesOrNext,
        onClick: () => {
          void loadVersionPickerReleases(component, versionPickerPage + 1);
        },
      }),
    ],
  );
  container.appendChild(paginationRow);

  return container;
}

function getComponentSubtitle(component: Tachyon.ComponentName): string {
  switch (component) {
    case 'tachyon':
      return tr(
        'Панель и сервис управления',
        'Web panel and management daemon',
      );
    case 'tachyon-core':
      return tr('Сетевое ядро маршрутизации', 'Network routing core');
    case 'warp-scanner':
      return tr(
        'Опциональный сканер конечных точек WARP',
        'Optional WARP endpoint scanner accelerator',
      );
    default:
      return '';
  }
}

function getComponentEditionTag(
  component: Tachyon.ComponentName,
  systemInfo: StoreType['diagnosticsSystemInfo'],
): 'Full' | 'Light' | null {
  if (component === 'warp-scanner') {
    return null;
  }
  const raw =
    component === 'tachyon'
      ? systemInfo.tachyon_edition || systemInfo.edition_capabilities?.edition
      : systemInfo.core_edition;
  const trimmed = String(raw || '')
    .trim()
    .toLowerCase();
  if (!trimmed || trimmed === 'unknown') {
    return null;
  }
  return normalizeEditionName(trimmed) === 'light' ? 'Light' : 'Full';
}

function renderComponentStatusCell(card: ComponentCard): HTMLElement {
  const sys = store.get().diagnosticsSystemInfo;
  const checkResult = getVisibleCheckResult(card.component);
  const notInstalled =
    (card.component === 'tachyon-core' &&
      isNotInstalled(sys.tachyon_core_version)) ||
    (card.component === 'warp-scanner' &&
      isNotInstalled(getComponentCurrentVersion('warp-scanner')));

  if (notInstalled) {
    return E('div', { class: 'tachyon_updates-row__status' }, [
      E('span', {
        class: 'tachyon_updates-status-dot tachyon_updates-status-dot--warn',
      }),
      E(
        'span',
        { class: 'tachyon_updates-row__status-text' },
        tr('Не установлен', 'Not installed'),
      ),
    ]);
  }

  if (!checkResult || !checkResult.status) {
    return E('div', { class: 'tachyon_updates-row__status' }, [
      E('span', {
        class: 'tachyon_updates-status-dot tachyon_updates-status-dot--neutral',
      }),
      E(
        'span',
        { class: 'tachyon_updates-row__status-text' },
        tr('Не проверялось', 'Not checked'),
      ),
    ]);
  }

  if (checkResult.status === 'latest') {
    return E('div', { class: 'tachyon_updates-row__status' }, [
      E('span', {
        class: 'tachyon_updates-status-dot tachyon_updates-status-dot--ok',
      }),
      E(
        'span',
        { class: 'tachyon_updates-row__status-text' },
        tr('Актуально', 'Up to date'),
      ),
    ]);
  }

  if (checkResult.status === 'outdated') {
    const versionToShow =
      checkResult.latest_version || card.latestVersion || card.version;
    const preLabel = getPrereleaseTagLabel(
      versionToShow,
      checkResult.prerelease,
    );
    const outdatedNodes: Node[] = [
      E('span', {
        class: 'tachyon_updates-status-dot tachyon_updates-status-dot--update',
      }),
      E(
        'span',
        { class: 'tachyon_updates-row__status-text' },
        tr('Доступна', 'Available'),
      ),
      E(
        'a',
        {
          class: 'tachyon_updates-row__status-link',
          href: '#',
          click: (e: Event) => {
            e.preventDefault();
            void openReleaseNotesModal({
              component: card.component,
              title: card.title,
              version: versionToShow,
              notes: checkResult.release_notes,
              releaseUrl: checkResult.release_url,
            });
          },
        },
        versionToShow,
      ),
    ];
    if (preLabel) {
      outdatedNodes.push(
        E('span', { class: 'tachyon-version-picker__prerelease' }, preLabel),
      );
    }
    return E('div', { class: 'tachyon_updates-row__status' }, outdatedNodes);
  }

  if (checkResult.status === 'outdated_same_release') {
    const build = describeSameReleaseBuild({
      currentSha: checkResult.current_sha,
      latestSha: checkResult.latest_sha,
    });
    const buildLabel = build.kind === 'sha' ? build.text : _('Rebuilt release');
    return E('div', { class: 'tachyon_updates-row__status' }, [
      E('span', {
        class: 'tachyon_updates-status-dot tachyon_updates-status-dot--update',
      }),
      E(
        'span',
        { class: 'tachyon_updates-row__status-text' },
        tr('Новая сборка', 'New build'),
      ),
      E(
        'span',
        {
          class: 'tachyon_updates-page__component__sha-info',
          title: _('Installed build → Available build'),
        },
        buildLabel,
      ),
    ]);
  }

  const versionToShow = checkResult.latest_version || card.latestVersion;
  const nodes: Node[] = [
    E('span', {
      class: 'tachyon_updates-status-dot tachyon_updates-status-dot--neutral',
    }),
    E(
      'span',
      { class: 'tachyon_updates-row__status-text' },
      tr('Новее релиза', 'Newer than release'),
    ),
  ];
  if (versionToShow) {
    nodes.push(
      E(
        'a',
        {
          class: 'tachyon_updates-row__status-link',
          href: '#',
          click: (e: Event) => {
            e.preventDefault();
            void openReleaseNotesModal({
              component: card.component,
              title: card.title,
              version: versionToShow,
              notes: checkResult.release_notes,
              releaseUrl: checkResult.release_url,
            });
          },
        },
        versionToShow,
      ),
    );
  }
  return E('div', { class: 'tachyon_updates-row__status' }, nodes);
}

function renderComponentActionMenu(
  card: ComponentCard,
  disabled: boolean,
): HTMLElement {
  const checkResult = getVisibleCheckResult(card.component);
  const reinstallAction = card.actions.find((a) => a.action === 'reinstall');
  const removeAction = card.actions.find((a) => a.action === 'remove');
  const rollbackAction = card.actions.find((a) => a.action === 'rollback');
  const sys = store.get().diagnosticsSystemInfo;
  const isInstalled = !(
    (card.component === 'tachyon-core' &&
      isNotInstalled(sys.tachyon_core_version)) ||
    (card.component === 'warp-scanner' &&
      isNotInstalled(getComponentCurrentVersion('warp-scanner')))
  );

  const items: Node[] = [
    E(
      'button',
      {
        type: 'button',
        class: 'tachyon_updates-menu__item',
        click: () => {
          openMenuComponent = null;
          renderUpdatesComponents();
          void openReleaseNotesModal({
            component: card.component,
            title: card.title,
            version:
              checkResult?.latest_version || card.latestVersion || card.version,
            notes: checkResult?.release_notes,
            releaseUrl: checkResult?.release_url,
          });
        },
      },
      tr('Что нового', "What's new"),
    ),
  ];

  if (isInstalled) {
    items.push(
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon_updates-menu__item',
          disabled: disabled || undefined,
          click: () => {
            openMenuComponent = null;
            renderUpdatesComponents();
            void runSilentCheckForComponent(card.component, true);
          },
        },
        tr('Проверить обновление', 'Check update'),
      ),
    );
  }

  if (reinstallAction) {
    items.push(
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon_updates-menu__item',
          disabled: disabled || undefined,
          click: () => {
            openMenuComponent = null;
            renderUpdatesComponents();
            if (shouldConfirmComponentAction(reinstallAction)) {
              confirmReinstallAction(reinstallAction, () => {
                void handleComponentAction(reinstallAction);
              });
              return;
            }
            void handleComponentAction(reinstallAction);
          },
        },
        reinstallAction.text,
      ),
    );
  }

  if (rollbackAction) {
    items.push(
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon_updates-menu__item',
          disabled: disabled || undefined,
          click: () => {
            openMenuComponent = null;
            renderUpdatesComponents();
            if (shouldConfirmComponentAction(rollbackAction)) {
              confirmReinstallAction(rollbackAction, () => {
                void handleComponentAction(rollbackAction);
              });
              return;
            }
            void handleComponentAction(rollbackAction);
          },
        },
        rollbackAction.text,
      ),
    );
  }

  if (removeAction) {
    items.push(
      E(
        'button',
        {
          type: 'button',
          class: 'tachyon_updates-menu__item',
          style: 'color:#dc2626;',
          disabled: disabled || undefined,
          click: () => {
            openMenuComponent = null;
            renderUpdatesComponents();
            if (shouldConfirmComponentAction(removeAction)) {
              confirmReinstallAction(removeAction, () => {
                void handleComponentAction(removeAction);
              });
              return;
            }
            void handleComponentAction(removeAction);
          },
        },
        removeAction.text,
      ),
    );
  }

  items.push(E('div', { class: 'tachyon_updates-menu__divider' }));

  items.push(
    E(
      'button',
      {
        type: 'button',
        class: 'tachyon_updates-menu__item',
        click: () => {
          openMenuComponent = null;
          renderUpdatesComponents();
          void copyToClipboard(`${card.title} ${card.version}`);
        },
      },
      tr('Скопировать версию', 'Copy version'),
    ),
  );

  if (card.repoUrl) {
    items.push(
      E(
        'a',
        {
          class: 'tachyon_updates-menu__item',
          href: card.repoUrl,
          target: '_blank',
          rel: 'noopener noreferrer',
          click: () => {
            openMenuComponent = null;
            renderUpdatesComponents();
          },
        },
        tr('Открыть на GitHub', 'Open on GitHub'),
      ),
    );
  }

  return E('div', { class: 'tachyon_updates-menu', role: 'menu' }, items);
}

function renderComponentRow(card: ComponentCard): HTMLElement {
  const updatesActions = store.get().updatesActions;
  const anyActionLoading = isAnyActionLoading();
  const systemInfoLoading = isSystemInfoLoading();
  const systemInfo = store.get().diagnosticsSystemInfo;
  const checkResult = getVisibleCheckResult(card.component);
  const notInstalled =
    (card.component === 'tachyon-core' &&
      isNotInstalled(systemInfo.tachyon_core_version)) ||
    (card.component === 'warp-scanner' &&
      isNotInstalled(getComponentCurrentVersion('warp-scanner')));
  const hasUpdate =
    checkResult?.status === 'outdated' ||
    checkResult?.status === 'outdated_same_release';
  const editionTag = notInstalled
    ? null
    : getComponentEditionTag(card.component, systemInfo);

  const titleChildren: Node[] = [
    E('span', { class: 'tachyon_updates-row__name' }, card.title),
    E(
      'span',
      {
        class: 'tachyon_updates-row__version',
        title: card.version,
      },
      card.version,
    ),
  ];
  if (editionTag) {
    titleChildren.push(
      E(
        'span',
        {
          class: `tachyon-badge tachyon-edition-badge tachyon-edition-badge--${editionTag.toLowerCase()}`,
        },
        editionTag,
      ),
    );
  }

  const identityCol = E('div', { class: 'tachyon_updates-row__identity' }, [
    E('div', { class: 'tachyon_updates-row__title-line' }, titleChildren),
    E(
      'div',
      { class: 'tachyon_updates-row__subtitle' },
      getComponentSubtitle(card.component),
    ),
  ]);

  const statusCol = renderComponentStatusCell(card);

  const actionNodes: Node[] = [];
  const installAction = getComponentInstallAction(card.component);
  const installLoading = updatesActions[installAction.key]?.loading;

  if (notInstalled || hasUpdate) {
    actionNodes.push(
      renderButton({
        classNames: ['cbi-button-save', 'tachyon_updates-row__btn'],
        text: notInstalled ? _('Install') : _('Update'),
        loading: installLoading,
        disabled: systemInfoLoading || (anyActionLoading && !installLoading),
        onClick: () => {
          if (shouldConfirmComponentAction(installAction)) {
            confirmReinstallAction(installAction, () => {
              void handleComponentAction(installAction);
            });
            return;
          }
          void handleComponentAction(installAction);
        },
      }),
    );
  }

  if (card.supportsVersions) {
    actionNodes.push(
      renderButton({
        classNames: ['tachyon_updates-row__btn'],
        text: _('Versions'),
        disabled: systemInfoLoading || anyActionLoading,
        onClick: () => void openVersionPickerModal(card.component),
      }),
    );
  }

  const menuOpen = openMenuComponent === card.component;
  const menuTriggerBtn = E(
    'button',
    {
      type: 'button',
      class: `tachyon_updates-menu-trigger ${menuOpen ? 'is-open' : ''}`,
      title: tr('Дополнительные действия', 'More actions'),
      'aria-label': tr('Дополнительные действия', 'More actions'),
      disabled: systemInfoLoading || undefined,
      click: (e: Event) => {
        e.stopPropagation();
        openMenuComponent = menuOpen ? null : card.component;
        renderUpdatesComponents();
      },
    },
    renderMoreHorizontalIcon(16),
  );
  menuTriggerBtn.setAttribute('aria-expanded', menuOpen ? 'true' : 'false');
  const menuChildren: Node[] = [menuTriggerBtn];
  if (menuOpen) {
    menuChildren.push(
      renderComponentActionMenu(card, systemInfoLoading || anyActionLoading),
    );
  }
  actionNodes.push(
    E('div', { class: 'tachyon_updates-menu-wrap' }, menuChildren),
  );

  const actionsCol = E(
    'div',
    { class: 'tachyon_updates-row__actions' },
    actionNodes,
  );

  return E('div', { class: 'tachyon_updates-row' }, [
    identityCol,
    statusCol,
    actionsCol,
  ]);
}

function renderUpdatesPanelHeader(): HTMLElement {
  const sys = store.get().diagnosticsSystemInfo;
  const systemInfoLoading = isSystemInfoLoading();
  const anyActionLoading = isAnyActionLoading();
  const tachyonCheck = getVisibleCheckResult('tachyon');
  const coreInstalled = !isNotInstalled(sys.tachyon_core_version);
  const coreCheck = coreInstalled
    ? getVisibleCheckResult('tachyon-core')
    : null;

  const tachyonOutdated =
    tachyonCheck?.status === 'outdated' ||
    tachyonCheck?.status === 'outdated_same_release';
  const coreOutdated =
    coreInstalled &&
    (coreCheck?.status === 'outdated' ||
      coreCheck?.status === 'outdated_same_release');
  const bothOutdated = tachyonOutdated && coreOutdated;
  const anyOutdated = tachyonOutdated || coreOutdated;
  const allCheckedLatest =
    tachyonCheck?.status === 'latest' &&
    (!coreInstalled || coreCheck?.status === 'latest');

  let summaryText = '';
  let summaryMod = 'neutral';
  if (checkingAllUpdates) {
    summaryText = tr('Проверка…', 'Checking…');
    summaryMod = 'checking';
  } else if (anyOutdated) {
    summaryText = tr('Доступно обновление', 'Update available');
    summaryMod = 'update';
  } else if (allCheckedLatest) {
    summaryText = tr('Всё актуально', 'All up to date');
    summaryMod = 'ok';
  }

  const leftChildren: Node[] = [
    E(
      'h4',
      { class: 'tachyon_updates-panel__title' },
      tr('Компоненты и ядро', 'Components & Core'),
    ),
  ];
  if (summaryText) {
    leftChildren.push(
      E(
        'span',
        {
          class: `tachyon_updates-summary-pill tachyon_updates-summary-pill--${summaryMod}`,
        },
        [
          E('span', {
            class: `tachyon_updates-status-dot tachyon_updates-status-dot--${summaryMod === 'checking' ? 'neutral' : summaryMod}`,
          }),
          summaryText,
        ],
      ),
    );
  }

  const rightChildren: Node[] = [renderUpdateChannelSelect('header')];
  if (bothOutdated) {
    rightChildren.push(
      renderButton({
        classNames: ['cbi-button-save', 'tachyon_updates-panel__btn'],
        text: tr('Обновить всё', 'Update all'),
        disabled: systemInfoLoading || anyActionLoading,
        onClick: () => void updateAllOutdated(),
      }),
    );
  }

  rightChildren.push(
    renderButton({
      classNames: ['tachyon_updates-panel__btn'],
      text: tr('Проверить обновления', 'Check updates'),
      icon: () => renderRefreshCwIcon(14),
      loading: checkingAllUpdates,
      disabled: systemInfoLoading || (anyActionLoading && !checkingAllUpdates),
      onClick: () => void checkAllUpdates(),
    }),
  );

  return E('div', { class: 'tachyon_updates-panel__header' }, [
    E('div', { class: 'tachyon_updates-panel__header-left' }, leftChildren),
    E('div', { class: 'tachyon_updates-panel__header-actions' }, rightChildren),
  ]);
}

function isComponentCardVisible(
  card: ComponentCard,
  systemInfo: Record<string, unknown>,
): boolean {
  const component = card.component;
  if (component === 'tachyon' || component === 'tachyon-core') {
    return true;
  }

  const optKey = `show_component_${component}`;
  const val = systemInfo[optKey];
  if (val === undefined || val === null || val === '') {
    return true;
  }
  return String(val) === '1' || val === 1;
}

function renderUpdatesComponents() {
  const container = document.getElementById('tachyon_updates-components');

  if (!container) {
    return;
  }

  const systemInfo = store.get().diagnosticsSystemInfo;

  const visibleCards = getComponentCards().filter((card) =>
    isComponentCardVisible(card, systemInfo),
  );

  const anyActionLoading = isAnyActionLoading();
  const componentsPanel = E('div', { class: 'tachyon_updates-panel' }, [
    renderUpdatesPanelHeader(),
    E(
      'div',
      { class: 'tachyon_updates-list' },
      visibleCards.map((card) => renderComponentRow(card)),
    ),
  ]);

  const editionCard = renderEditionCard({
    systemInfo,
    disabled: anyActionLoading,
    onRerender: () => renderUpdatesComponents(),
  });
  const safeUpdatePanel = renderSafeUpdateBanner({
    disabled: anyActionLoading,
    onRerender: () => renderUpdatesComponents(),
  });
  const allBlocks = [safeUpdatePanel, componentsPanel, editionCard];

  return preserveScrollForPage(() => {
    const activeEl =
      typeof document !== 'undefined' &&
      document.activeElement instanceof HTMLElement &&
      container.contains(document.activeElement)
        ? document.activeElement
        : null;
    const activeId = activeEl?.id || '';
    const selectionStart =
      activeEl instanceof HTMLInputElement ? activeEl.selectionStart : null;
    const selectionEnd =
      activeEl instanceof HTMLInputElement ? activeEl.selectionEnd : null;

    container.replaceChildren(...allBlocks);

    if (activeId) {
      const nextFocusEl = document.getElementById(activeId);
      if (nextFocusEl instanceof HTMLElement) {
        nextFocusEl.focus({ preventScroll: true });
        if (
          nextFocusEl instanceof HTMLInputElement &&
          selectionStart !== null &&
          selectionEnd !== null
        ) {
          try {
            nextFocusEl.setSelectionRange(selectionStart, selectionEnd);
          } catch {
            // ignore unsupported input types
          }
        }
      }
    }
  });
}

function onStoreUpdate(
  _next: StoreType,
  _prev: StoreType,
  diff: Partial<StoreType>,
) {
  if (
    diff.diagnosticsSystemInfo ||
    diff.updatesActions ||
    diff.updatesChecks ||
    diff.diagnosticsActions ||
    diff.servicesInfoWidget
  ) {
    renderUpdatesComponents();
  }
}

function applyComponentUpdateCheckCache(
  componentUpdateCheckCache: Tachyon.ComponentUpdateCheckCache,
) {
  componentUpdateCheckCacheResolved = true;

  const resolvedChannel = componentUpdateCheckCache.update_channel
    ? normalizeUpdateChannel(componentUpdateCheckCache.update_channel)
    : store.get().diagnosticsSystemInfo.component_update_channel
      ? normalizeUpdateChannel(
          store.get().diagnosticsSystemInfo.component_update_channel,
        )
      : null;

  const channelChanged = Boolean(
    resolvedChannel &&
      lastKnownUpdateChannel &&
      resolvedChannel !== lastKnownUpdateChannel,
  );
  if (resolvedChannel) {
    activeUpdateChannel = resolvedChannel;
    lastKnownUpdateChannel = resolvedChannel;
  }
  if (channelChanged) {
    versionPickerReleasesCache.invalidate();
  }

  if (componentUpdateCheckCache.enabled) {
    store.reset(['updatesChecks']);
    applyCachedCheckResults(componentUpdateCheckCache.results);
  }

  if (
    shouldResetCheckResultsOnMount({
      anyActionLoading: isAnyActionLoading(),
      preserveCheckResultsOnNextMount,
      persistentCacheEnabled: componentUpdateCheckCache.enabled,
    })
  ) {
    store.reset(['updatesChecks']);
  }

  return {
    channelChanged,
    resolvedChannel: resolvedChannel || getActiveUpdateChannel(),
    hasCachedResults: componentUpdateCheckCache.results.length > 0,
  };
}

function handleDocumentClickForMenu(e: MouseEvent) {
  if (!openMenuComponent) {
    return;
  }
  const target = e.target;
  if (
    target instanceof Element &&
    target.closest('.tachyon_updates-menu-wrap')
  ) {
    return;
  }
  openMenuComponent = null;
  renderUpdatesComponents();
}

function handleKeydownForMenu(e: KeyboardEvent) {
  if (e.key === 'Escape' && openMenuComponent) {
    openMenuComponent = null;
    renderUpdatesComponents();
  }
}

async function onPageMount() {
  onPageUnmount();

  updatesMounted = true;
  updatesMountId += 1;
  const mountId = updatesMountId;
  if (typeof document !== 'undefined') {
    document.addEventListener('click', handleDocumentClickForMenu);
    document.addEventListener('keydown', handleKeydownForMenu);
  }
  const cachedRuntimeState = getCachedRuntimeUiState();
  const hasRuntimeSnapshot = Boolean(cachedRuntimeState);
  const needsFreshStateBeforeRender =
    shouldRefreshComponentStateBeforeRender(cachedRuntimeState);
  const runtimeStateRefreshPromise =
    !hasRuntimeSnapshot || needsFreshStateBeforeRender
      ? refreshRuntimeUiState({ force: true })
      : null;
  const prefetchedComponentUpdateCheckCache = componentUpdateCheckCacheSnapshot;

  if (prefetchedComponentUpdateCheckCache) {
    applyComponentUpdateCheckCache(prefetchedComponentUpdateCheckCache);
  }

  store.subscribe(onStoreUpdate);
  startComponentActionStateWatcher();
  void ensureSystemInfo();
  void refreshSafeUpdateStatus(() => renderUpdatesComponents());
  renderUpdatesComponents();

  const componentUpdateCheckCache = await loadComponentUpdateCheckCache({
    force: Boolean(prefetchedComponentUpdateCheckCache),
  });

  if (!updatesMounted || mountId !== updatesMountId) {
    return;
  }

  const { channelChanged, resolvedChannel, hasCachedResults } =
    applyComponentUpdateCheckCache(componentUpdateCheckCache);
  preserveCheckResultsOnNextMount = false;
  renderUpdatesComponents();

  if (
    !hasCachedResults &&
    (channelChanged ||
      (resolvedChannel === 'beta' &&
        !autoCheckedChannelsInSession.has(resolvedChannel))) &&
    !isAnyActionLoading() &&
    !checkingAllUpdates
  ) {
    autoCheckedChannelsInSession.add(resolvedChannel);
    void checkAllUpdates();
  }

  if (runtimeStateRefreshPromise) {
    await runtimeStateRefreshPromise;

    if (!updatesMounted || mountId !== updatesMountId) {
      return;
    }
  }

  renderUpdatesComponents();
  if (
    shouldRefreshRuntimeStateAfterMount({
      hasRuntimeSnapshot,
      refreshInFlight: Boolean(runtimeStateRefreshPromise),
    })
  ) {
    void refreshRuntimeUiState({ force: true });
  }
}

function onPageUnmount() {
  updatesMounted = false;
  updatesMountId += 1;
  activeVersionPickerComponent = null;
  versionPickerModalBody = null;
  openMenuComponent = null;
  if (typeof document !== 'undefined') {
    document.removeEventListener('click', handleDocumentClickForMenu);
    document.removeEventListener('keydown', handleKeydownForMenu);
  }
  stopComponentActionStateWatcher();
  store.unsubscribe(onStoreUpdate);
}

function registerLifecycleListeners() {
  if (updatesLifecycleRegistered) {
    return;
  }

  updatesLifecycleRegistered = true;

  store.subscribe((next, prev, diff) => {
    if (
      diff.tabService &&
      next.tabService.current !== prev.tabService.current
    ) {
      const isUpdatesVisible = next.tabService.current === 'updates';

      if (isUpdatesVisible) {
        return onPageMount();
      }

      if (updatesMounted) {
        return onPageUnmount();
      }
    }
  });
}

export async function initController(): Promise<void> {
  if (updatesControllerInitialized) {
    return;
  }

  updatesControllerInitialized = true;

  onMount('updates-status')
    .then(() => {
      logger.debug('[UPDATES]', 'initController', 'onMount');
      registerLifecycleListeners();
      if (
        store.get().tabService.current === 'updates' ||
        isActiveLuciTab('updates')
      ) {
        return onPageMount();
      }
    })
    .catch((error) => {
      logger.error('[UPDATES]', 'initController failed', error);
    });
}
