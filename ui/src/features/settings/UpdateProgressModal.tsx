import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { IconClock } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { buildCompareUrl, copyToClipboard } from './UpdatesModals';

interface JobRecordPayload {
  id?: string;
  kind?: string;
  status?: string;
  phase?: string;
  progress_pct?: number;
  logs?: string[];
  result?: Record<string, unknown>;
}

export interface UpdateProgressOptions {
  component: string;
  componentTitle?: string;
  action: string;
  jobId?: string;
  useComponentJobStatus?: boolean;
  currentVersion?: string;
  targetVersion?: string;
  currentSha?: string;
  targetSha?: string;
  expectedVersion?: string;
  expectedSha?: string;
  expectedEdition?: 'full' | 'light';
  repo?: string;
  compareUrl?: string;
  releaseUrl?: string;
  reloadOnComplete?: boolean;
  autoCloseMs?: number;
  onInstall?: () => void;
  installText?: string;
  onComplete?: (ok: boolean, data: Record<string, unknown>) => void;
  result?: Record<string, unknown> | null;
  title?: string;
  initialMessage?: string;
}

interface UpdateProgressBodyProps extends Omit<UpdateProgressOptions, 'result' | 'title'> {
  initialResult?: Record<string, unknown> | null;
  onClose: () => void;
}

const PHASE_LABELS: Record<string, { ru: string; en: string }> = {
  starting: { ru: 'Подготовка операции', en: 'Preparing operation' },
  checking: { ru: 'Проверка релизов', en: 'Checking releases' },
  downloading: { ru: 'Загрузка', en: 'Downloading' },
  extracting: { ru: 'Распаковка', en: 'Extracting' },
  verifying: { ru: 'Проверка контрольной суммы', en: 'Verifying checksum' },
  backup: { ru: 'Создание резервной копии', en: 'Creating backup' },
  installing: { ru: 'Установка обновления', en: 'Installing update' },
  removing: { ru: 'Удаление', en: 'Removing' },
  restarting: { ru: 'Перезапуск службы', en: 'Restarting service' },
  rollback: { ru: 'Откат', en: 'Rolling back' },
  completed: { ru: 'Завершено', en: 'Completed' },
  done: { ru: 'Завершено', en: 'Completed' },
  failed: { ru: 'Ошибка', en: 'Failed' },
};

function formatSha(sha?: string): string {
  if (!sha) return '';
  const clean = sha.trim();
  return clean.length >= 7 ? clean.slice(0, 7) : clean;
}

const ANSI_ESCAPE_RE = new RegExp(`${String.fromCharCode(27)}\\[[0-9;]*[a-zA-Z]`, 'g');

function cleanOperationError(raw: unknown): string {
  let text = String(raw ?? '').replace(ANSI_ESCAPE_RE, '').trim();
  if (text.includes('Near here') || /^[-=~_^]{3,}$/m.test(text)) {
    text = text
      .split('\n')
      .filter(
        (line) =>
          !line.includes('Near here') &&
          !/^[\s\-_^]+$/.test(line) &&
          line.trim() !== '',
      )
      .join(' ')
      .trim();
  }
  return text;
}

function formatElapsed(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds));
  const mins = Math.floor(safe / 60);
  const secs = safe % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

export function renderVersionBadgeText(opts: {
  currentVersion?: string;
  targetVersion?: string;
  currentSha?: string;
  targetSha?: string;
  action: string;
}): string {
  const cVer = (opts.currentVersion ?? '').trim();
  const tVer = (opts.targetVersion ?? '').trim();
  const cSha = formatSha(opts.currentSha);
  const tSha = formatSha(opts.targetSha);

  if (tVer) {
    if (cVer === tVer) {
      if (cSha && tSha && cSha !== tSha) return `${cVer} (${cSha} → ${tSha})`;
      if (tSha) return `${cVer} (${tSha})`;
      if (cSha) return `${cVer} (${cSha} → ${tr('новая сборка', 'new build')})`;
      return `${cVer} (${tr('новая сборка', 'new build')})`;
    }
    const currentPart = cVer ? (cSha ? `${cVer} (${cSha})` : cVer) : '';
    const targetPart = tSha ? `${tVer} (${tSha})` : tVer;
    return currentPart ? `${currentPart} → ${targetPart}` : targetPart;
  }
  if (cVer) return cSha || cVer;
  return opts.action;
}

function isComponentJob(jobId?: string, explicitFlag?: boolean): boolean {
  if (explicitFlag) return true;
  if (!jobId) return false;
  return jobId.startsWith('comp-') || jobId.startsWith('cli-edition-');
}

function isOutdatedCheckStatus(status: string): boolean {
  return status === 'outdated' || status === 'outdated_same_release';
}

function UpdateProgressBody({
  component,
  componentTitle,
  action,
  jobId,
  useComponentJobStatus,
  currentVersion,
  targetVersion: initialTargetVersion,
  currentSha,
  targetSha: initialTargetSha,
  expectedVersion,
  expectedSha,
  expectedEdition,
  repo,
  compareUrl,
  releaseUrl,
  reloadOnComplete,
  autoCloseMs,
  onInstall,
  installText,
  onComplete,
  initialResult,
  initialMessage,
  onClose,
}: UpdateProgressBodyProps) {
  const isCheckAction = action === 'check_update';
  const hasSyncResult = Boolean(initialResult && typeof initialResult === 'object');
  const syncOk = hasSyncResult ? initialResult!.ok !== false : true;
  const syncLogs =
    hasSyncResult && Array.isArray(initialResult!.logs)
      ? (initialResult!.logs as string[]).join('\n')
      : typeof initialResult?.log === 'string'
        ? initialResult.log
        : '';

  const [statusText, setStatusText] = useState(
    hasSyncResult
      ? (syncOk
          ? String(
              initialResult!.error ??
                initialResult!.message ??
                tr('Операция завершена', 'Operation complete'),
            )
          : cleanOperationError(
              initialResult!.error ??
                initialResult!.message ??
                tr('Ошибка обновления', 'Update failed'),
            ) || tr('Ошибка обновления', 'Update failed'))
      : initialMessage || tr('Операция запущена, ожидание журнала…', 'Operation started, waiting for logs…'),
  );
  const [phaseRaw, setPhaseRaw] = useState(hasSyncResult ? (syncOk ? 'completed' : 'failed') : 'starting');
  const [done, setDone] = useState(hasSyncResult);
  const [failed, setFailed] = useState(hasSyncResult && !syncOk);
  const [progressPct, setProgressPct] = useState<number>(hasSyncResult ? 100 : 0);
  const [log, setLog] = useState(syncLogs);
  const [elapsedSeconds, setElapsedSeconds] = useState(0);
  const [targetVersion, setTargetVersion] = useState(initialTargetVersion);
  const [targetSha, setTargetSha] = useState(initialTargetSha);
  const [liveCompareUrl, setLiveCompareUrl] = useState(compareUrl ?? '');
  const [reloading, setReloading] = useState(false);
  const [reloadStatus, setReloadStatus] = useState('');
  const [checkUpdateFound, setCheckUpdateFound] = useState<{
    latestVersion: string;
    latestSha?: string;
    status: string;
  } | null>(null);

  const logOffsetRef = useRef(0);
  const autoCloseRef = useRef<number | null>(null);
  const reloadActiveRef = useRef(false);
  const logPreRef = useRef<HTMLPreElement | null>(null);
  const settledRef = useRef(hasSyncResult);
  const targetVersionRef = useRef(initialTargetVersion);
  const targetShaRef = useRef(initialTargetSha);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;
  const onInstallRef = useRef(onInstall);
  onInstallRef.current = onInstall;
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;

  const notifyComplete = (ok: boolean, data: Record<string, unknown>) => {
    if (settledRef.current) return;
    settledRef.current = true;
    onCompleteRef.current?.(ok, data);
  };

  useEffect(() => {
    if (done) return;
    const timer = window.setInterval(() => {
      setElapsedSeconds((prev) => prev + 1);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [done]);

  useEffect(() => {
    if (logPreRef.current) {
      logPreRef.current.scrollTop = logPreRef.current.scrollHeight;
    }
  }, [log]);

  useEffect(() => {
    return () => {
      reloadActiveRef.current = false;
      if (autoCloseRef.current !== null) {
        window.clearTimeout(autoCloseRef.current);
        autoCloseRef.current = null;
      }
      if (!settledRef.current) {
        settledRef.current = true;
        onCompleteRef.current?.(false, { cancelled: true });
      }
    };
  }, []);

  useEffect(() => {
    if (hasSyncResult) return;
    let active = true;
    let timer: number | null = null;

    const scheduleAutoClose = (hasInstallCta: boolean) => {
      if (hasInstallCta || reloadOnComplete) return;
      const delay = autoCloseMs ?? (isCheckAction ? 1200 : 0);
      if (delay > 0) {
        autoCloseRef.current = window.setTimeout(() => {
          autoCloseRef.current = null;
          if (active) onCloseRef.current();
        }, delay);
      }
    };

    const triggerReloadProbe = (resolvedTargetVer?: string, resolvedTargetSha?: string) => {
      if (!reloadOnComplete) return;
      setReloading(true);
      reloadActiveRef.current = true;
      setReloadStatus(tr('Ожидание перезапуска служб роутера…', 'Waiting for router services to restart…'));

      const normTargetVer = (expectedVersion || resolvedTargetVer || '').replace(/^v/i, '').trim();
      const normTargetSha = formatSha(expectedSha || resolvedTargetSha).toLowerCase();
      const normTargetEdition = (expectedEdition || '').trim().toLowerCase();
      const normInitialVer = (currentVersion || '').replace(/^v/i, '').trim();
      const normInitialSha = formatSha(currentSha).toLowerCase();
      const verifyIdentity = component === 'tachyon' || Boolean(normTargetVer || normTargetSha || normTargetEdition);
      const expectingChange = Boolean(
        (normTargetVer && normTargetVer !== normInitialVer) ||
          (normTargetSha && normTargetSha !== normInitialSha) ||
          normTargetEdition,
      );
      const maxAttempts = 30;
      let attempts = 0;
      let sawUnavailable = false;

      const probe = async () => {
        if (!active || !reloadActiveRef.current) return;
        attempts += 1;
        setReloadStatus(
          `${tr('Проверка готовности панели и ядра…', 'Verifying router and service readiness…')} (${attempts}/${maxAttempts})`,
        );
        try {
          const boot = await endpoints.bootstrap.get();
          if (!active || !reloadActiveRef.current) return;
          const sys = (boot?.system ?? {}) as Record<string, unknown>;
          const curVer = String(sys.tachyon_version ?? '').replace(/^v/i, '').trim();
          const curSha = formatSha(String(sys.tachyon_commit_sha ?? '')).toLowerCase();
          const curEdition = String(boot?.edition ?? sys.tachyon_edition ?? '').trim().toLowerCase();

          const verMismatch = Boolean(normTargetVer && curVer && curVer !== normTargetVer);
          const shaMismatch = Boolean(
            normTargetSha &&
              curSha &&
              curSha !== normTargetSha &&
              (!normTargetVer || normTargetVer === curVer),
          );
          const editionMismatch = Boolean(
            normTargetEdition && curEdition && curEdition !== normTargetEdition,
          );

          if (verifyIdentity && (verMismatch || shaMismatch || editionMismatch) && attempts < maxAttempts - 2) {
            timer = window.setTimeout(() => void probe(), 1500);
            return;
          }
          if (verifyIdentity && !expectingChange && !sawUnavailable && attempts < 2) {
            timer = window.setTimeout(() => void probe(), 1500);
            return;
          }
          setReloadStatus(tr('Службы запущены. Перезагрузка страницы…', 'Services are online. Reloading page…'));
          timer = window.setTimeout(() => {
            if (active && reloadActiveRef.current && typeof window !== 'undefined') {
              window.location.reload();
            }
          }, 800);
          return;
        } catch {
          sawUnavailable = true;
          if (attempts < maxAttempts && active && reloadActiveRef.current) {
            timer = window.setTimeout(() => void probe(), 1500);
            return;
          }
          if (active && reloadActiveRef.current) {
            setReloadStatus(
              tr('Службы перезапущены. Обновите страницу.', 'Services restarted. Reload page.'),
            );
          }
        }
      };

      timer = window.setTimeout(() => void probe(), 3500);
    };

    const pollComponentJob = async (id: string) => {
      const st = await endpoints.components.jobStatus(id);
      if (!active) return;

      try {
        const logResp = await endpoints.components.jobLog(id, logOffsetRef.current);
        const chunk = typeof logResp.log === 'string' ? logResp.log : '';
        if (chunk && active) {
          setLog((prev) => prev + chunk);
        }
        if (typeof logResp.offset === 'number') {
          logOffsetRef.current = logResp.offset;
        }
      } catch {
        // Optional log endpoint failure should not block job completion tracking.
      }

      if (st.phase) setPhaseRaw(String(st.phase));
      const latestVer = String(st.latest_version ?? '').trim();
      const latestShaVal = String(st.latest_sha ?? '').trim();
      if (latestVer) {
        targetVersionRef.current = latestVer;
        setTargetVersion(latestVer);
      }
      if (latestShaVal) {
        targetShaRef.current = latestShaVal;
        setTargetSha(latestShaVal);
      }
      if (typeof st.compare_url === 'string' && st.compare_url.trim()) {
        setLiveCompareUrl(st.compare_url.trim());
      }

      const pct = Number(st.progress_pct ?? 0);
      if (Number.isFinite(pct) && pct > 0) setProgressPct(pct);

      const runningFlag = st.running === true;
      const completedFlag = st.completed === true || st.running === false;
      const statusStr = String(st.status ?? '').toLowerCase();
      const isTerminal =
        completedFlag ||
        statusStr === 'done' ||
        statusStr === 'completed' ||
        statusStr === 'ok' ||
        statusStr === 'success' ||
        statusStr === 'failed' ||
        statusStr === 'error' ||
        (isCheckAction && Boolean(st.status) && !runningFlag);

      if (isTerminal && !runningFlag) {
        setDone(true);
        const exitBad = typeof st.exit_code === 'number' && st.exit_code !== 0;
        const isFailed =
          st.success === false ||
          exitBad ||
          statusStr === 'failed' ||
          statusStr === 'error';
        setPhaseRaw(isFailed ? 'failed' : 'completed');
        setFailed(isFailed);
        const rawMsg =
          st.error ??
          st.message ??
          (isFailed
            ? tr('Ошибка обновления', 'Update failed')
            : tr('Операция завершена', 'Operation complete'));
        setStatusText(
          isFailed ? cleanOperationError(rawMsg) || tr('Ошибка обновления', 'Update failed') : String(rawMsg),
        );
        notifyComplete(!isFailed, st);
        if (!isFailed) {
          setProgressPct(100);
          const foundUpdate = isCheckAction && isOutdatedCheckStatus(statusStr);
          if (foundUpdate) {
            setCheckUpdateFound({
              latestVersion: latestVer || String(st.latest_tag ?? ''),
              latestSha: latestShaVal || undefined,
              status: statusStr,
            });
          }
          if (reloadOnComplete) {
            triggerReloadProbe(
              latestVer || targetVersionRef.current,
              latestShaVal || targetShaRef.current,
            );
          } else {
            scheduleAutoClose(isCheckAction ? foundUpdate : Boolean(onInstallRef.current));
          }
        }
        return;
      }

      setStatusText(
        String(st.message ?? '') ||
          `${tr('Выполняется операция…', 'Running operation…')}${pct > 0 ? ` ${pct}%` : ''}`,
      );
      timer = window.setTimeout(() => void poll(), 1200);
    };

    const poll = async () => {
      try {
        if (jobId && isComponentJob(jobId, useComponentJobStatus)) {
          await pollComponentJob(jobId);
          return;
        }
        const resp = await endpoints.monitoring.jobs();
        if (!active) return;
        const jobs = Array.isArray(resp.jobs)
          ? (resp.jobs as JobRecordPayload[])
          : [];
        const match =
          (jobId ? jobs.find((j) => j.id === jobId) : undefined) ??
          jobs.find((j) => j.kind === component);

        if (!match) {
          timer = window.setTimeout(() => void poll(), 1200);
          return;
        }
        if (match.phase) setPhaseRaw(String(match.phase));
        const pct = Number(match.progress_pct ?? 0);
        if (Number.isFinite(pct)) setProgressPct(pct);
        if (Array.isArray(match.logs) && match.logs.length > 0) {
          setLog(match.logs.join('\n'));
        }
        const status = String(match.status ?? '').toLowerCase();
        const isTerminal =
          status === 'done' ||
          status === 'completed' ||
          status === 'ok' ||
          status === 'success' ||
          status === 'failed' ||
          status === 'error';
        if (isTerminal) {
          setDone(true);
          const resObj = (match.result ?? {}) as Record<string, unknown>;
          const isFailed =
            status === 'failed' || status === 'error' || resObj.ok === false;
          setPhaseRaw(isFailed ? 'failed' : 'completed');
          setFailed(isFailed);
          const rawMsg =
            resObj.error ??
            resObj.message ??
            (isFailed
              ? tr('Ошибка обновления', 'Update failed')
              : tr('Операция завершена', 'Operation complete'));
          setStatusText(
            isFailed ? cleanOperationError(rawMsg) || tr('Ошибка обновления', 'Update failed') : String(rawMsg),
          );
          notifyComplete(!isFailed, resObj);
          if (!isFailed) {
            if (reloadOnComplete) {
              triggerReloadProbe(targetVersionRef.current, targetShaRef.current);
            } else {
              scheduleAutoClose(Boolean(onInstallRef.current));
            }
          }
          return;
        }
        setStatusText(
          `${tr('Выполняется операция…', 'Running operation…')} ${pct}%`,
        );
        timer = window.setTimeout(() => void poll(), 1200);
      } catch (err) {
        if (!active) return;
        setDone(true);
        setFailed(true);
        setPhaseRaw('failed');
        const msg =
          cleanOperationError(err instanceof Error ? err.message : '') ||
          tr('Ошибка чтения статуса', 'Failed to read status');
        setStatusText(msg);
        notifyComplete(false, { ok: false, error: msg });
      }
    };

    void poll();
    return () => {
      active = false;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [
    component,
    action,
    isCheckAction,
    jobId,
    useComponentJobStatus,
    hasSyncResult,
    reloadOnComplete,
    autoCloseMs,
    currentVersion,
    currentSha,
    expectedVersion,
    expectedSha,
    expectedEdition,
  ]);

  const phaseInfo = PHASE_LABELS[phaseRaw.toLowerCase()];
  const phaseLabel = phaseInfo
    ? tr(phaseInfo.ru, phaseInfo.en)
    : phaseRaw || (progressPct > 0 ? `${progressPct}%` : '');
  const versionBadge = renderVersionBadgeText({
    currentVersion,
    targetVersion,
    currentSha,
    targetSha,
    action,
  });

  const handleReloadNow = () => {
    reloadActiveRef.current = false;
    if (typeof window !== 'undefined') window.location.reload();
  };

  const effectiveCompareUrl =
    currentVersion && targetVersion && currentVersion.trim() === targetVersion.trim()
      ? buildCompareUrl(repo || releaseUrl || '', currentSha, targetSha, liveCompareUrl)
      : '';

  return (
    <div class="tachyon-update-modal__body ty-stack" data-update-progress-modal>
      <div class="tachyon-update-modal__header">
        <div class="tachyon-update-modal__header-info">
          <strong class="tachyon-update-modal__component-name">
            {componentTitle || component}
          </strong>
          {effectiveCompareUrl ? (
            <a
              href={effectiveCompareUrl}
              target="_blank"
              rel="noopener noreferrer"
              class="tachyon-update-modal__version-badge tachyon-update-modal__version-badge--link ty-tabnum"
              data-update-version-badge
              data-update-compare-link
              title={tr('Сравнить на GitHub', 'Compare on GitHub')}
            >
              {versionBadge}
            </a>
          ) : (
            <span class="tachyon-update-modal__version-badge ty-tabnum" data-update-version-badge>
              {versionBadge}
            </span>
          )}
        </div>
        {phaseLabel && (
          <span
            class={`tachyon-update-modal__phase-badge${failed ? ' is-error' : done ? ' is-done' : ''}`}
            data-update-phase-badge
          >
            {phaseLabel}
          </span>
        )}
        <span class="tachyon-update-modal__timer-badge ty-tabnum" data-update-timer-badge>
          <IconClock size={12} />
          <span>{formatElapsed(elapsedSeconds)}</span>
        </span>
      </div>

      {done && !reloading ? (
        <div
          class={failed ? 'tachyon-update-modal__error-banner' : 'tachyon-update-modal__success-banner'}
          role="status"
        >
          <span aria-hidden="true">{failed ? '!' : '✓'}</span>
          <span>{statusText}</span>
        </div>
      ) : (
        <p style={{ margin: 0, fontSize: '13px', color: failed ? 'var(--danger)' : 'var(--text2)' }}>
          {reloading ? reloadStatus || tr('Перезапуск служб, ожидание готовности…', 'Restarting services, waiting…') : statusText}
        </p>
      )}

      <div class="tachyon-update-modal__log-panel">
        <div class="tachyon-update-modal__log-header">
          <strong>{tr('Журнал операции', 'Operation log')}</strong>
          <button
            type="button"
            class="btn btn-sm tachyon-update-modal__log-copy"
            disabled={!log}
            onClick={() => void copyToClipboard(log, 'Лог скопирован', 'Log copied')}
          >
            {tr('Копировать лог', 'Copy log')}
          </button>
        </div>
        <pre ref={logPreRef} class="tachyon-update-modal__log mono">
          {log || tr('Операция запущена, ожидание журнала…', 'Operation started, waiting for logs…')}
        </pre>
      </div>

      <ModalActions>
        {done && !failed && (isCheckAction ? Boolean(checkUpdateFound) : Boolean(onInstall)) && onInstall && (
          <button
            type="button"
            class="btn btn-sm btn-primary"
            data-update-modal-install-btn
            onClick={() => {
              onClose();
              onInstall();
            }}
          >
            {installText ||
              (checkUpdateFound?.latestVersion
                ? tr(`Установить ${checkUpdateFound.latestVersion}`, `Install ${checkUpdateFound.latestVersion}`)
                : tr('Установить', 'Install'))}
          </button>
        )}
        {reloading && (
          <button
            type="button"
            class="btn btn-sm btn-primary"
            data-update-modal-reload-btn
            onClick={handleReloadNow}
          >
            {tr('Перезагрузить страницу', 'Reload now')}
          </button>
        )}
        {effectiveCompareUrl && done && !failed && (
          <a
            href={effectiveCompareUrl}
            target="_blank"
            rel="noopener noreferrer"
            class="btn btn-sm"
            data-update-modal-compare-btn
          >
            {tr('Сравнить на GitHub', 'Compare on GitHub')}
          </a>
        )}
        {releaseUrl && done && !failed && (
          <a
            href={releaseUrl}
            target="_blank"
            rel="noopener noreferrer"
            class="btn btn-sm"
          >
            {tr('Что нового?', "What's new?")}
          </a>
        )}
        <button type="button" class="btn btn-sm" onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openUpdateProgressModal(opts: UpdateProgressOptions): string {
  let modalId = '';
  const compLabel = opts.componentTitle || opts.component;
  const defaultTitle =
    opts.action === 'check_update'
      ? `${tr('Проверка обновлений…', 'Checking for updates…')}: ${compLabel}`
      : opts.action === 'remove'
        ? `${tr('Удаление', 'Removing')} ${compLabel}...`
        : `${tr('Обновление', 'Updating')} ${compLabel}...`;
  modalId = openModal({
    title: opts.title ?? defaultTitle,
    size: 'md',
    content: (
      <UpdateProgressBody
        component={opts.component}
        componentTitle={opts.componentTitle}
        action={opts.action}
        jobId={opts.jobId}
        useComponentJobStatus={opts.useComponentJobStatus}
        currentVersion={opts.currentVersion}
        targetVersion={opts.targetVersion}
        currentSha={opts.currentSha}
        targetSha={opts.targetSha}
        expectedVersion={opts.expectedVersion}
        expectedSha={opts.expectedSha}
        expectedEdition={opts.expectedEdition}
        repo={opts.repo}
        compareUrl={opts.compareUrl}
        releaseUrl={opts.releaseUrl}
        reloadOnComplete={opts.reloadOnComplete}
        autoCloseMs={opts.autoCloseMs}
        onInstall={opts.onInstall}
        installText={opts.installText}
        onComplete={opts.onComplete}
        initialResult={opts.result}
        initialMessage={opts.initialMessage}
        onClose={() => {
          if (modalId) closeModal(modalId);
        }}
      />
    ),
  });
  return modalId;
}
