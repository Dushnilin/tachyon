import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { copyToClipboard } from './UpdatesModals';

interface JobRecordPayload {
  id?: string;
  kind?: string;
  status?: string;
  phase?: string;
  progress_pct?: number;
  logs?: string[];
  result?: Record<string, unknown>;
}

interface UpdateProgressBodyProps {
  component: string;
  action: string;
  jobId?: string;
  releaseUrl?: string;
  reloadOnComplete?: boolean;
  initialResult?: Record<string, unknown> | null;
  initialMessage?: string;
  onClose: () => void;
}

function UpdateProgressBody({
  component,
  action,
  jobId,
  releaseUrl,
  reloadOnComplete,
  initialResult,
  initialMessage,
  onClose,
}: UpdateProgressBodyProps) {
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
      ? String(
          initialResult!.error ??
            initialResult!.message ??
            (syncOk
              ? tr('Операция завершена', 'Operation complete')
              : tr('Ошибка обновления', 'Update failed')),
        )
      : initialMessage || tr('Выполняется операция…', 'Running operation…'),
  );
  const [phaseLabel, setPhaseLabel] = useState(hasSyncResult ? 'done' : 'running');
  const [done, setDone] = useState(hasSyncResult);
  const [failed, setFailed] = useState(hasSyncResult && !syncOk);
  const [progressPct, setProgressPct] = useState<number>(hasSyncResult ? 100 : 0);
  const [log, setLog] = useState(syncLogs);
  const [reloading, setReloading] = useState(false);
  const logOffsetRef = useRef(0);

  useEffect(() => {
    if (hasSyncResult) return;
    let active = true;
    let timer: number | null = null;

    const triggerReloadProbe = () => {
      if (!reloadOnComplete) return;
      setReloading(true);
      let attempts = 0;
      const probe = async () => {
        if (!active) return;
        attempts += 1;
        try {
          await endpoints.meta.get();
          if (active && typeof window !== 'undefined') {
            window.location.reload();
          }
          return;
        } catch {
          if (attempts < 20 && active) {
            timer = window.setTimeout(() => void probe(), 1500);
          } else if (active) {
            setReloading(false);
          }
        }
      };
      timer = window.setTimeout(() => void probe(), 1500);
    };

    const poll = async () => {
      try {
        const resp = await endpoints.monitoring.jobs();
        if (!active) return;
        const jobs = Array.isArray(resp.jobs)
          ? (resp.jobs as JobRecordPayload[])
          : [];
        const match =
          (jobId ? jobs.find((j) => j.id === jobId) : undefined) ??
          jobs.find((j) => j.kind === component);

        if (jobId && (!match || !Array.isArray(match.logs) || match.logs.length === 0)) {
          try {
            const logResp = await endpoints.components.jobLog(jobId, logOffsetRef.current);
            const chunk = typeof logResp.log === 'string' ? logResp.log : '';
            if (chunk && active) {
              setLog((prev) => prev + chunk);
            }
            if (typeof logResp.offset === 'number') {
              logOffsetRef.current = logResp.offset;
            }
          } catch {
            // Optional streaming log endpoint.
          }
        }

        if (!match) {
          timer = window.setTimeout(() => void poll(), 1200);
          return;
        }
        if (match.phase) setPhaseLabel(String(match.phase));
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
          setPhaseLabel(status);
          const resObj = (match.result ?? {}) as Record<string, unknown>;
          const isFailed =
            status === 'failed' || status === 'error' || resObj.ok === false;
          setFailed(isFailed);
          setStatusText(
            String(
              resObj.error ??
                resObj.message ??
                (isFailed
                  ? tr('Ошибка обновления', 'Update failed')
                  : tr('Операция завершена', 'Operation complete')),
            ),
          );
          if (!isFailed) triggerReloadProbe();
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
        setStatusText(
          err instanceof Error ? err.message : tr('Ошибка чтения статуса', 'Failed to read status'),
        );
      }
    };

    void poll();
    return () => {
      active = false;
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [component, action, jobId, hasSyncResult, reloadOnComplete]);

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
        <strong style={{ fontSize: '13px' }}>
          {component} — {action}
        </strong>
        <span class="tachyon-stream-tag ty-tabnum">
          {failed
            ? tr('Ошибка', 'Error')
            : done
              ? tr('Готово', 'Done')
              : `${phaseLabel} · ${progressPct}%`}
        </span>
      </div>
      <p style={{ margin: 0, fontSize: '13px', color: failed ? 'var(--bad)' : 'var(--text2)' }}>
        {reloading
          ? tr('Служба перезапускается, ожидание готовности…', 'Services restarting, waiting for panel…')
          : statusText}
      </p>
      {log && (
        <pre
          class="mono"
          style={{
            margin: 0,
            padding: '10px',
            maxHeight: '220px',
            overflow: 'auto',
            borderRadius: 'var(--r-btn)',
            border: '1px solid var(--border)',
            background: 'var(--bg)',
            fontSize: '11.5px',
          }}
        >
          {log}
        </pre>
      )}
      <ModalActions>
        {log && (
          <button
            type="button"
            class="btn btn-sm"
            style={{ marginRight: 'auto' }}
            onClick={() => void copyToClipboard(log, 'Лог скопирован', 'Log copied')}
          >
            {tr('Копировать лог', 'Copy log')}
          </button>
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
        <button type="button" class="btn" onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openUpdateProgressModal(opts: {
  component: string;
  action: string;
  jobId?: string;
  releaseUrl?: string;
  reloadOnComplete?: boolean;
  result?: Record<string, unknown> | null;
  title?: string;
  initialMessage?: string;
}): string {
  let modalId = '';
  modalId = openModal({
    title: opts.title ?? tr('Ход обновления', 'Update progress'),
    size: 'md',
    content: (
      <UpdateProgressBody
        component={opts.component}
        action={opts.action}
        jobId={opts.jobId}
        releaseUrl={opts.releaseUrl}
        reloadOnComplete={opts.reloadOnComplete}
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
