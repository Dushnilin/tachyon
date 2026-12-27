import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';

interface UpdateProgressBodyProps {
  component: string;
  action: string;
  initialMessage?: string;
  onClose: () => void;
}

function UpdateProgressBody({
  component,
  action,
  initialMessage,
  onClose,
}: UpdateProgressBodyProps) {
  const [statusText, setStatusText] = useState(
    initialMessage || tr('Выполняется операция…', 'Running operation…'),
  );
  const [done, setDone] = useState(false);
  const [failed, setFailed] = useState(false);
  const [log, setLog] = useState('');

  useEffect(() => {
    let active = true;
    let timer: number | null = null;

    const poll = async () => {
      try {
        const st = await endpoints.updates.status();
        if (!active) return;
        const msg = String(st.message ?? st.status ?? '');
        if (msg) setStatusText(msg);
        if (typeof st.log === 'string') setLog(st.log);
        const isRunning = Boolean(st.running);
        if (!isRunning) {
          setDone(true);
          if (st.ok === false || st.error) {
            setFailed(true);
            setStatusText(String(st.error ?? msg ?? tr('Ошибка обновления', 'Update failed')));
          } else {
            setStatusText(msg || tr('Операция завершена', 'Operation complete'));
          }
          return;
        }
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
  }, [component, action]);

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ justifyContent: 'space-between', gap: '8px' }}>
        <strong style={{ fontSize: '13px' }}>
          {component} — {action}
        </strong>
        <span class="tachyon-stream-tag">
          {failed
            ? tr('Ошибка', 'Error')
            : done
              ? tr('Готово', 'Done')
              : tr('В процессе', 'In progress')}
        </span>
      </div>
      <p style={{ margin: 0, fontSize: '13px', color: failed ? 'var(--bad)' : 'var(--text2)' }}>
        {statusText}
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
        initialMessage={opts.initialMessage}
        onClose={() => {
          if (modalId) closeModal(modalId);
        }}
      />
    ),
  });
  return modalId;
}
