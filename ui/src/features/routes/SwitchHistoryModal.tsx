/* @tachyon-full-only:start */
import { useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconRefresh } from '../../components/Icons';
import { tr } from '../../i18n';
import { asNumber, asRecord, asString } from '../dashboard/helpers';
import { formatUnixTime } from './types';

interface SwitchEventRow {
  timestamp: number;
  group: string;
  groupLabel: string;
  from: string;
  fromLabel: string;
  to: string;
  toLabel: string;
  primaryLabel?: string;
  reason: string;
  source?: string;
  observed?: boolean;
  priority?: boolean;
  decidedAt?: number;
  trigger?: string;
  oldLevel?: number;
  newLevel?: number;
  fromDelayMs?: number;
  toDelayMs?: number;
  fromDelayAt?: string;
  toDelayAt?: string;
  checkUrls?: string[];
  fromQuarantined?: boolean;
  toQuarantined?: boolean;
  onBackup?: boolean;
  primaryHealthy?: boolean;
  primaryFailures?: number;
  previousSwitchAt?: number;
  probe?: {
    member?: string;
    url?: string;
    checked_at?: string;
    category?: string;
    http_status?: number;
    latency_ms?: number;
    elapsed_ms?: number;
    stability_cost_ms?: number;
    stability_limit_ms?: number;
  };
  policy?: {
    mode?: string;
    priority_cost_limit_ms?: number;
    tolerance_ms?: number;
    tolerance_applied?: boolean;
  };
  quarantined?: string[];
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

const optStr = (v: unknown) => asString(v, '') || undefined;
const optNum = (v: unknown) => (typeof v === 'number' ? v : undefined);
const optBool = (v: unknown) => (typeof v === 'boolean' ? v : undefined);

function inferReason(
  rawReason: string,
  onBackup?: boolean,
  oldLevel?: number,
  newLevel?: number,
): string {
  const r = rawReason.trim().toLowerCase();
  if (r && r !== 'unknown') return r;
  if (onBackup === true || (oldLevel !== undefined && newLevel !== undefined && newLevel > oldLevel)) {
    return 'failover';
  }
  if (onBackup === false && oldLevel !== undefined && newLevel !== undefined && newLevel < oldLevel) {
    return 'recovery';
  }
  return 'switch';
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
    const group = asString(rec.group ?? rec.section ?? rec.source ?? rec.kind, 'system');
    const from = asString(rec.from ?? rec.old_node ?? rec.prev, '');
    const to = asString(rec.to ?? rec.new_node ?? rec.next, '');
    const rp = rec.probe && typeof rec.probe === 'object' ? asRecord(rec.probe) : null;
    const rpol = rec.policy && typeof rec.policy === 'object' ? asRecord(rec.policy) : null;
    const qRaw = Array.isArray(rec.quarantined_members)
      ? rec.quarantined_members
      : Array.isArray(rec.quarantined)
        ? rec.quarantined
        : [];
    const oldLevel = optNum(rec.old_level);
    const newLevel = optNum(rec.new_level);
    const onBackup = optBool(rec.on_backup);
    const rawReason = asString(rec.reason ?? rec.event ?? rec.action, '');
    const checkUrls = Array.isArray(rec.check_urls)
      ? rec.check_urls.map((u) => asString(u)).filter(Boolean)
      : undefined;
    rows.push({
      timestamp: asNumber(rec.timestamp ?? rec.ts ?? rec.unix, 0),
      group,
      groupLabel: asString(rec.group_display_name, group),
      from,
      fromLabel: asString(rec.from_display_name, from),
      to,
      toLabel: asString(rec.to_display_name, to),
      primaryLabel: optStr(rec.primary_display_name ?? rec.primary),
      reason: inferReason(rawReason, onBackup, oldLevel, newLevel),
      source: optStr(rec.source),
      observed: optBool(rec.observed),
      priority: optBool(rec.priority),
      decidedAt: optNum(rec.decided_at),
      trigger: optStr(rec.trigger),
      oldLevel,
      newLevel,
      fromDelayMs: optNum(rec.from_delay_ms),
      toDelayMs: optNum(rec.to_delay_ms),
      fromDelayAt: optStr(rec.from_delay_at),
      toDelayAt: optStr(rec.to_delay_at),
      checkUrls: checkUrls && checkUrls.length ? checkUrls : undefined,
      fromQuarantined: optBool(rec.from_quarantined),
      toQuarantined: optBool(rec.to_quarantined),
      onBackup,
      primaryHealthy: optBool(rec.primary_healthy),
      primaryFailures: optNum(rec.primary_failures),
      previousSwitchAt: optNum(rec.previous_switch_at),
      probe: rp
        ? {
            member: optStr(rp.member),
            url: optStr(rp.url),
            checked_at: optStr(rp.checked_at),
            category: optStr(rp.category),
            http_status: optNum(rp.http_status),
            latency_ms: optNum(rp.latency_ms),
            elapsed_ms: optNum(rp.elapsed_ms),
            stability_cost_ms: optNum(rp.stability_cost_ms),
            stability_limit_ms: optNum(rp.stability_limit_ms),
          }
        : undefined,
      policy: rpol
        ? {
            mode: optStr(rpol.mode),
            priority_cost_limit_ms: optNum(rpol.priority_cost_limit_ms),
            tolerance_ms: optNum(rpol.tolerance_ms),
            tolerance_applied:
              typeof rpol.tolerance_applied === 'boolean' ? rpol.tolerance_applied : undefined,
          }
        : undefined,
      quarantined: qRaw
        .map((q) => (typeof q === 'string' ? q : asString(asRecord(q).member)))
        .filter(Boolean),
      message: optStr(rec.message ?? rec.summary ?? rec.detail),
    });
  }
  return rows.sort((a, b) => b.timestamp - a.timestamp);
}

const SOURCE_LABELS: Record<string, string> = {
  legacy_priority: 'Priority (1.x)',
  clash_proxies: 'Clash API /proxies',
  core_failover: 'Core API /tachyon/failover',
};

const TRIGGER_LABELS: Record<string, [string, string]> = {
  probe: ['Периодическая проверка', 'Periodic probe'],
  passive_failure: ['Отказ соединения', 'Connection failure'],
  early_abort: ['Обрыв потока', 'Early abort'],
  api_restore: ['API возврат', 'API restore'],
  api_select: ['API выбор', 'API select'],
};

function DetailList({ rows }: { rows: Array<[string, string | undefined]> }) {
  const visible = rows.filter(([, v]) => Boolean(v));
  if (visible.length === 0) return null;
  return (
    <div class="ty-stack" style={{ gap: '3px', marginTop: '4px' }}>
      {visible.map(([label, value]) => (
        <div
          key={label}
          style={{ display: 'flex', justifyContent: 'space-between', gap: '10px', fontSize: '11.5px', borderTop: '1px solid var(--border)', paddingTop: '3px' }}
        >
          <span class="ty-muted">{label}</span>
          <span class="mono" style={{ textAlign: 'right', wordBreak: 'break-word' }}>{value}</span>
        </div>
      ))}
    </div>
  );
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
      const resp = await endpoints.core.switchHistory({
        limit: 100,
        ...(groupFilter ? { group: groupFilter } : {}),
        ...(reasonFilter ? { reason: reasonFilter } : {}),
      });
      setEvents(normalizeEvents(resp));
    } catch (err) {
      const status = (err as { status?: number })?.status;
      if (status === 404 || (err instanceof Error && /\b404\b/.test(err.message))) {
        setEvents([]);
      } else {
        setError(
          err instanceof Error
            ? err.message
            : tr('История переключений недоступна', 'Switch history is unavailable'),
        );
      }
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const groups = useMemo(
    () => Array.from(new Map(events.map((e) => [e.group, e.groupLabel])).entries()),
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
          {groups.map(([g, label]) => (
            <option key={g} value={g}>
              {label}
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

        <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void load()}>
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
          {filtered.map((ev, idx) => {
            const p = ev.probe;
            const pol = ev.policy;
            const probeParts = p
              ? [
                  p.category || '',
                  p.http_status && p.http_status > 0 ? `HTTP ${p.http_status}` : '',
                  p.latency_ms && p.latency_ms > 0 ? `${p.latency_ms} ms` : '',
                  p.elapsed_ms && p.elapsed_ms > 0 ? `${tr('длительность', 'elapsed')} ${p.elapsed_ms} ms` : '',
                  p.stability_cost_ms && p.stability_cost_ms > 0
                    ? `${tr('стабильность', 'stability cost')} ${p.stability_cost_ms} ms${p.stability_limit_ms ? ` / ${p.stability_limit_ms} ms` : ''}`
                    : '',
                ].filter(Boolean).join(' · ')
              : '';
            const policyParts = pol
              ? [
                  pol.mode ? `${tr('режим', 'mode')}: ${pol.mode}` : '',
                  pol.priority_cost_limit_ms !== undefined
                    ? `${tr('порог стабильности', 'stability limit')}: ${pol.priority_cost_limit_ms} ms`
                    : '',
                  pol.tolerance_applied === false
                    ? tr('допуск задержки отключён (строгий Priority)', 'tolerance disabled (strict Priority)')
                    : pol.tolerance_ms !== undefined
                      ? `${tr('допуск задержки', 'tolerance')}: ${pol.tolerance_ms} ms`
                      : '',
                ].filter(Boolean).join(' · ')
              : '';
            const srcLabel = ev.source ? SOURCE_LABELS[ev.source] || ev.source : undefined;
            const trigPair = ev.trigger ? TRIGGER_LABELS[ev.trigger] : undefined;
            const levels =
              ev.oldLevel !== undefined && ev.newLevel !== undefined
                ? `L${ev.oldLevel} → L${ev.newLevel}`
                : ev.oldLevel !== undefined
                  ? `L${ev.oldLevel}`
                  : ev.newLevel !== undefined
                    ? `L${ev.newLevel}`
                    : '';

            return (
              <div
                key={`${ev.timestamp}-${ev.group}-${idx}`}
                class="ty-tracer-step"
                style={{ flexDirection: 'column', gap: '4px', alignItems: 'stretch' }}
              >
                <div style={{ display: 'flex', justifyContent: 'space-between', width: '100%', gap: '8px', flexWrap: 'wrap' }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
                    <span class="tachyon-studio-badge tachyon-studio-badge--proxy">
                      {ev.groupLabel}
                    </span>
                    <strong style={{ fontSize: '12.5px' }}>{reasonLabel(ev.reason)}</strong>
                    {(ev.toDelayMs !== undefined || (p?.latency_ms !== undefined && p.latency_ms > 0)) && (
                      <span class="tachyon-studio-badge tachyon-studio-badge--proto tabnum">
                        {ev.toDelayMs ?? p?.latency_ms} ms
                      </span>
                    )}
                  </div>
                  <span class="ty-muted" style={{ fontSize: '11px', fontVariantNumeric: 'tabular-nums' }}>
                    {formatUnixTime(ev.timestamp)}
                  </span>
                </div>

                {(ev.fromLabel || ev.toLabel) && (
                  <div style={{ fontSize: '12px', fontFamily: 'var(--mono)', display: 'flex', alignItems: 'center', gap: '6px', flexWrap: 'wrap' }}>
                    <span>{ev.fromLabel || '—'}</span>
                    {ev.fromDelayMs !== undefined && <span class="ty-muted">({ev.fromDelayMs} ms)</span>}
                    <span class="tachyon-studio-card__pipe-arrow">→</span>
                    <strong>{ev.toLabel || '—'}</strong>
                    {ev.toDelayMs !== undefined && <span class="ty-muted">({ev.toDelayMs} ms)</span>}
                  </div>
                )}

                {ev.message && <div class="ty-muted" style={{ fontSize: '12px' }}>{ev.message}</div>}

                <details style={{ marginTop: '2px' }}>
                  <summary class="ty-muted" style={{ fontSize: '11.5px', cursor: 'pointer' }}>
                    {tr('Подробности события', 'Event details')}
                  </summary>
                  <DetailList
                    rows={[
                      [tr('Источник', 'Source'), srcLabel],
                      [tr('Режим', 'Mode'), ev.observed ? (ev.priority ? 'Priority' : 'URLTest') : undefined],
                      [tr('Время решения ядра', 'Core decision time'), ev.decidedAt !== undefined ? formatUnixTime(ev.decidedAt) : undefined],
                      [tr('Триггер переключения', 'Switch trigger'), trigPair ? tr(trigPair[0], trigPair[1]) : ev.trigger],
                      [tr('Проверявшийся узел', 'Probed node'), p?.member],
                      [tr('URL проверки', 'Probe URL'), p?.url],
                      [tr('Время пробы', 'Probe checked at'), p?.checked_at],
                      [tr('Итог проверки', 'Probe outcome'), probeParts],
                      [tr('URL-ы проверки', 'Check URLs'), ev.checkUrls ? ev.checkUrls.join(', ') : undefined],
                      [tr('Параметры политики', 'Policy parameters'), policyParts],
                      [tr('Уровни Priority', 'Priority tiers'), levels],
                      [tr('На резерве', 'On backup'), ev.onBackup !== undefined ? (ev.onBackup ? tr('Да', 'Yes') : tr('Нет', 'No')) : undefined],
                      [tr('Основной узел', 'Primary node'), ev.primaryLabel],
                      [tr('Основной исправен', 'Primary healthy'), ev.primaryHealthy !== undefined ? (ev.primaryHealthy ? tr('Да', 'Yes') : tr('Нет', 'No')) : undefined],
                      [tr('Ошибок основного', 'Primary failures'), ev.primaryFailures !== undefined ? String(ev.primaryFailures) : undefined],
                      [tr('Замер старого узла', 'Old node delay at'), ev.fromDelayAt],
                      [tr('Замер нового узла', 'New node delay at'), ev.toDelayAt],
                      [tr('Карантин (было / стало)', 'Quarantined (from / to)'),
                        ev.fromQuarantined !== undefined || ev.toQuarantined !== undefined
                          ? `${ev.fromQuarantined ? tr('да', 'yes') : tr('нет', 'no')} → ${ev.toQuarantined ? tr('да', 'yes') : tr('нет', 'no')}`
                          : undefined],
                      [tr('Предыдущее переключение', 'Previous switch at'), ev.previousSwitchAt !== undefined ? formatUnixTime(ev.previousSwitchAt) : undefined],
                      [tr('Карантин', 'Quarantine'), ev.quarantined && ev.quarantined.length > 0 ? ev.quarantined.join(', ') : undefined],
                    ]}
                  />
                </details>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
