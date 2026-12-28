/* @tachyon-full-only:start */
import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconRefresh } from '../../components/Icons';
import { tr } from '../../i18n';
import { asNumber, asString } from '../dashboard/helpers';
import { formatUnixTime } from './types';

interface SwitchEventRow {
  timestamp: number;
  group: string;
  from: string;
  to: string;
  reason: string;
  fromDelayMs?: number;
  toDelayMs?: number;
  message?: string;
}

function reasonLabel(reason: string): string {
  switch (reason) {
    case 'initial':
      return tr('Первичный выбор', 'Initial selection');
    case 'failover':
      return tr('Переход на резерв', 'Failover');
    case 'recovery':
      return tr('Восстановление', 'Recovery');
    case 'faster_same_tier':
    case 'better_candidate_selected':
      return tr('Более быстрый узел того же уровня', 'Faster node in the same tier');
    case 'switch':
      return tr('Переключение', 'Switch');
    case 'active_ineligible':
    case 'active_member_ineligible':
    case 'active_unhealthy':
      return tr('Активный узел недоступен', 'Active node unavailable');
    case 'higher_priority_eligible':
      return tr('Возврат на более приоритетный узел', 'Returned to higher-priority node');
    case 'manual_restore':
      return tr('Ручной возврат на основной узел', 'Manual restore to primary');
    case 'desync_degradation':
    case 'native_desync_degradation':
      return tr('Деградация потока Desync', 'Desync stream degradation');
    default:
      return reason || tr('Событие', 'Event');
  }
}

function normalizeEvents(resp: JsonRecord): SwitchEventRow[] {
  const rawList = Array.isArray(resp.events)
    ? resp.events
    : Array.isArray(resp.items)
      ? resp.items
      : [];
  const rows: SwitchEventRow[] = [];
  for (const item of rawList) {
    if (!item || typeof item !== 'object') continue;
    const rec = item as JsonRecord;
    const rawTs = asNumber(rec.timestamp ?? rec.ts ?? rec.unix, 0);
    rows.push({
      timestamp: rawTs,
      group: asString(rec.group ?? rec.section ?? rec.source ?? rec.kind, 'system'),
      from: asString(rec.from ?? rec.old_node ?? rec.prev, ''),
      to: asString(rec.to ?? rec.new_node ?? rec.next, ''),
      reason: asString(rec.reason ?? rec.event ?? rec.action, 'switch'),
      fromDelayMs: typeof rec.from_delay_ms === 'number' ? rec.from_delay_ms : undefined,
      toDelayMs: typeof rec.to_delay_ms === 'number' ? rec.to_delay_ms : undefined,
      message: asString(rec.message ?? rec.summary ?? rec.detail, '') || undefined,
    });
  }
  return rows.sort((a, b) => b.timestamp - a.timestamp);
}

export function SwitchHistoryModal() {
  const [events, setEvents] = useState<SwitchEventRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');
  const [groupFilter, setGroupFilter] = useState('');
  const [reasonFilter, setReasonFilter] = useState('');

  const load = async () => {
    setLoading(true);
    setError('');
    try {
      const resp = await endpoints.diagnostics.incidents();
      setEvents(normalizeEvents(resp));
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : tr('История переключений недоступна', 'Switch history is unavailable'),
      );
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const groups = useMemo(
    () => Array.from(new Set(events.map((e) => e.group))).sort(),
    [events],
  );
  const reasons = useMemo(
    () => Array.from(new Set(events.map((e) => e.reason))).sort(),
    [events],
  );
  const filtered = useMemo(
    () =>
      events.filter(
        (e) =>
          (!groupFilter || e.group === groupFilter) &&
          (!reasonFilter || e.reason === reasonFilter),
      ),
    [events, groupFilter, reasonFilter],
  );

  return (
    <div class="ty-stack">
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px', alignItems: 'center' }}>
        <select
          class="ty-select"
          aria-label={tr('Группа', 'Group')}
          style={{ width: 'auto', minWidth: '150px' }}
          disabled={groups.length === 0}
          value={groupFilter}
          onChange={(e) => setGroupFilter((e.currentTarget as HTMLSelectElement).value)}
        >
          <option value="">{tr('Все группы', 'All groups')}</option>
          {groups.map((g) => (
            <option key={g} value={g}>
              {g}
            </option>
          ))}
        </select>

        <select
          class="ty-select"
          aria-label={tr('Причина', 'Reason')}
          style={{ width: 'auto', minWidth: '170px' }}
          disabled={reasons.length === 0}
          value={reasonFilter}
          onChange={(e) => setReasonFilter((e.currentTarget as HTMLSelectElement).value)}
        >
          <option value="">{tr('Все причины', 'All reasons')}</option>
          {reasons.map((r) => (
            <option key={r} value={r}>
              {reasonLabel(r)}
            </option>
          ))}
        </select>

        <button
          type="button"
          class="btn btn-sm"
          disabled={loading}
          onClick={() => void load()}
        >
          <IconRefresh size={13} />
          <span>{tr('Обновить', 'Refresh')}</span>
        </button>
      </div>

      {loading && (
        <div class="ty-muted" role="status" style={{ fontSize: '12.5px' }}>
          {tr('Загрузка…', 'Loading…')}
        </div>
      )}

      {!loading && error && (
        <div
          role="alert"
          style={{
            padding: '10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--danger-soft)',
            border: '1px solid var(--danger-border)',
            color: 'var(--danger)',
            fontSize: '12.5px',
          }}
        >
          {error}
        </div>
      )}

      {!loading && !error && filtered.length === 0 && (
        <div class="ty-muted" role="status" style={{ fontSize: '12.5px' }}>
          {events.length > 0
            ? tr('Нет событий по выбранным фильтрам', 'No events match the selected filters')
            : tr('Переключений пока не зарегистрировано', 'No switches recorded yet')}
        </div>
      )}

      {!loading && filtered.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px', maxHeight: '420px', overflowY: 'auto' }}>
          {filtered.map((ev, idx) => (
            <div
              key={`${ev.timestamp}-${ev.group}-${idx}`}
              class="ty-tracer-step"
              style={{ flexDirection: 'column', gap: '4px' }}
            >
              <div style={{ display: 'flex', justifyContent: 'space-between', width: '100%', gap: '8px', flexWrap: 'wrap' }}>
                <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
                  <span class="tachyon-studio-badge tachyon-studio-badge--proxy">
                    {ev.group}
                  </span>
                  <strong style={{ fontSize: '12.5px' }}>{reasonLabel(ev.reason)}</strong>
                </div>
                <span class="ty-muted" style={{ fontSize: '11px', fontVariantNumeric: 'tabular-nums' }}>
                  {formatUnixTime(ev.timestamp)}
                </span>
              </div>

              {(ev.from || ev.to) && (
                <div style={{ fontSize: '12px', fontFamily: 'var(--mono)', display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
                  <span>{ev.from || '—'}</span>
                  {ev.fromDelayMs !== undefined && (
                    <span class="ty-muted">({ev.fromDelayMs} ms)</span>
                  )}
                  <span class="tachyon-studio-card__pipe-arrow">→</span>
                  <strong>{ev.to || '—'}</strong>
                  {ev.toDelayMs !== undefined && (
                    <span class="ty-muted">({ev.toDelayMs} ms)</span>
                  )}
                </div>
              )}

              {ev.message && (
                <div class="ty-muted" style={{ fontSize: '12px' }}>
                  {ev.message}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
