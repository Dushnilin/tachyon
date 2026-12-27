import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';

interface StrategyResult {
  preset: string;
  label: string;
  success: boolean;
  latencyMs: number;
}

function StrategyFuzzerModalContent({ modalId }: { modalId: string }) {
  const [target, setTarget] = useState('www.youtube.com');
  const [running, setRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [recommended, setRecommended] = useState('');
  const [bestLatency, setBestLatency] = useState<number | null>(null);
  const [rows, setRows] = useState<StrategyResult[]>([]);

  const runFuzzer = async () => {
    setRunning(true);
    setError(null);
    try {
      const res = asRecord(await endpoints.diagnostics.fuzzer({ target: target.trim() || 'www.youtube.com' }));
      setRecommended(asString(res.recommended_preset));
      setBestLatency(res.best_latency_ms !== null && res.best_latency_ms !== undefined ? asNumber(res.best_latency_ms, 0) : null);
      const list = asArray(res.strategies ?? res.results).map((item) => {
        const rec = asRecord(item);
        return {
          preset: asString(rec.preset),
          label: asString(rec.label, asString(rec.preset)),
          success: asBool(rec.success, false),
          latencyMs: asNumber(rec.latency_ms, 0),
        };
      });
      setRows(list);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка подбора стратегии', 'Strategy probe failed')));
    } finally {
      setRunning(false);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 200px' }}
          value={target}
          onInput={(e) => setTarget((e.currentTarget as HTMLInputElement).value)}
          placeholder="www.youtube.com"
        />
        <button
          type="button"
          class="btn btn-primary"
          disabled={running}
          onClick={() => void runFuzzer()}
        >
          {running ? tr('Тестирование...', 'Probing...') : tr('Запустить подбор', 'Run fuzzer')}
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {recommended && (
        <div class="tachyon-health-card is-ok">
          <div>
            <div style={{ fontWeight: 600, fontSize: '12.5px' }}>
              {tr('Рекомендуемый пресет', 'Recommended preset')}: <code>{recommended}</code>
            </div>
            {bestLatency !== null && (
              <div class="ty-muted" style={{ fontSize: '12px', fontVariantNumeric: 'tabular-nums' }}>
                {tr('Лучшая задержка', 'Best latency')}: {bestLatency} ms
              </div>
            )}
          </div>
          <span class="badge badge-ok">OK</span>
        </div>
      )}

      {rows.length > 0 && (
        <div class="tbl-wrap">
          <table class="ty-table" style={{ fontVariantNumeric: 'tabular-nums' }}>
            <thead>
              <tr>
                <th>{tr('Пресет', 'Preset')}</th>
                <th>{tr('Описание', 'Label')}</th>
                <th>{tr('Статус', 'Status')}</th>
                <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr key={row.preset}>
                  <td style={{ fontFamily: 'var(--mono)' }}>{row.preset}</td>
                  <td>{row.label}</td>
                  <td>
                    <span class={`badge ${row.success ? 'badge-ok' : 'badge-danger'}`}>
                      {row.success ? 'OK' : tr('Сбой', 'Fail')}
                    </span>
                  </td>
                  <td style={{ textAlign: 'right' }}>
                    {row.success ? `${row.latencyMs} ms` : '—'}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openStrategyFuzzerModal(): void {
  const modalId = 'diag-strategy-fuzzer';
  openModal({
    id: modalId,
    title: tr('Подбор стратегии десинхронизации', 'Desync Strategy Fuzzer'),
    size: 'lg',
    content: <StrategyFuzzerModalContent modalId={modalId} />,
  });
}
