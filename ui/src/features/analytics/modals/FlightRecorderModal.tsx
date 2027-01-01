import { useCallback, useEffect, useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconCopy, IconDownload, IconRefresh, IconRoute, IconTrash } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { toYaml } from '../../../helpers/yamlSerialize';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { openRouteExplainModal } from '../diagnostic/RoutingModals';
import {
  asArray,
  asNumber,
  asRecord,
  asString,
  copyText,
  downloadBlobFile,
  extractErrorMessage,
  humanizeRouteTag,
  prettyBytes,
} from '../helpers';

export type FlightKind = 'ok' | 'err' | 'block' | 'zero';

export function classifyFlightRecord(fl: JsonRecord): { kind: FlightKind; text: string; tone: string } {
  const st = asString(fl.status, 'ok').toLowerCase();
  const out = asString(fl.outbound).toLowerCase();
  const errD = asString(fl.error_detail).toLowerCase();
  if (out === 'block' || out === 'reject' || st === 'rejected' || errD === 'blocked by outbound') {
    return { kind: 'block', text: 'BLK', tone: 'is-block' };
  }
  if (st === 'zero_transfer') return { kind: 'zero', text: '0 B', tone: 'is-warn' };
  if (
    ['ok', 'completed', 'closed', 'done', 'success', 'finished'].includes(st) ||
    (st === 'closed_by_api' && !asString(fl.error_kind) && !errD)
  ) {
    return { kind: 'ok', text: 'OK', tone: 'is-ok' };
  }
  return { kind: 'err', text: 'ERR', tone: 'is-danger' };
}

const recKey = (fl: JsonRecord, i: number) => asString(fl.id) || `${asNumber(fl.timestamp_ms ?? fl.ts, 0)}-${i}`;

const stripPort = (addr: string) => {
  const s = addr.trim();
  if (!s) return '';
  if (s.startsWith('[')) {
    const end = s.indexOf(']');
    return end > 1 ? s.slice(1, end) : s;
  }
  const idx = s.lastIndexOf(':');
  return idx > 0 && s.indexOf(':') === idx ? s.slice(0, idx) : s;
};

const fmtTime = (raw: unknown, full: boolean) => {
  const n = asNumber(raw, 0);
  if (!n) return '—';
  const d = new Date(n > 1e12 ? n : n * 1000);
  if (Number.isNaN(d.getTime())) return '—';
  const p = (v: number) => String(v).padStart(2, '0');
  const t = `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  return full ? `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${t}` : t;
};

export interface FlightRecorderModalOptions {
  initialEntries?: JsonRecord[];
  initialMeta?: JsonRecord | null;
  initialSelectedKey?: string;
  onCleared?: () => void;
}

type StatusFilter = 'all' | FlightKind | 'desync';

function FlightRecorderModalContent({ modalId, options }: { modalId: string; options?: FlightRecorderModalOptions }) {
  const [entries, setEntries] = useState<JsonRecord[]>(options?.initialEntries ?? []);
  const [meta, setMeta] = useState<JsonRecord>(asRecord(options?.initialMeta));
  const [loading, setLoading] = useState(!options?.initialEntries?.length);
  const [clearing, setClearing] = useState(false);
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all');
  const [protoFilter, setProtoFilter] = useState<'all' | 'tcp' | 'udp'>('all');
  const [query, setQuery] = useState('');
  const [selectedKey, setSelectedKey] = useState(options?.initialSelectedKey ?? '');

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = asRecord(await endpoints.diagnostics.flight());
      setEntries(asArray(res.entries ?? res.records).map(asRecord));
      setMeta(res);
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const counts = useMemo(() => {
    const c = { all: entries.length, ok: 0, err: 0, block: 0, zero: 0, desync: 0 };
    for (const fl of entries) {
      c[classifyFlightRecord(fl).kind]++;
      if (asString(fl.desync_strategy)) c.desync++;
    }
    return c;
  }, [entries]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return entries.filter((fl) => {
      if (statusFilter === 'desync' ? !asString(fl.desync_strategy) : statusFilter !== 'all' && classifyFlightRecord(fl).kind !== statusFilter) {
        return false;
      }
      if (protoFilter !== 'all' && asString(fl.network, 'tcp').toLowerCase() !== protoFilter) return false;
      if (!q) return true;
      return [fl.host, fl.destination, fl.source, fl.outbound, fl.leaf_outbound, fl.inbound, fl.rule, fl.desync_strategy, fl.error_kind, fl.error_detail, fl.dns_upstream, fl.auth_user, fl.status]
        .some((v) => asString(v).toLowerCase().includes(q));
    });
  }, [entries, statusFilter, protoFilter, query]);

  const selected = useMemo(
    () => (selectedKey && filtered.find((fl, i) => recKey(fl, i) === selectedKey)) || filtered[0] || null,
    [filtered, selectedKey],
  );

  const handleClear = async () => {
    setClearing(true);
    try {
      await endpoints.diagnostics.clearFlight();
      setEntries([]);
      setMeta({});
      setSelectedKey('');
      showToast(tr('Журнал бортового самописца очищен', 'Flight recorder log cleared'), 'success');
      options?.onCleared?.();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setClearing(false);
    }
  };

  const copyJson = (data: unknown) =>
    void copyText(JSON.stringify(data, null, 2)).then((ok) =>
      showToast(ok ? tr('Скопировано', 'Copied') : tr('Ошибка', 'Error'), ok ? 'success' : 'warn'),
    );

  const ringTotal = asNumber(meta.total_in_ring ?? meta.total ?? meta.count, entries.length);
  const blkTotal = asNumber(meta.blocked_ring_total, counts.block);
  const chips: Array<[StatusFilter, string, number]> = [
    ['all', tr('Все', 'All'), counts.all],
    ['err', 'ERR', counts.err],
    ['ok', 'OK', counts.ok],
    ['block', 'BLK', counts.block],
    ...(counts.zero > 0 ? [['zero', '0 B', counts.zero] as [StatusFilter, string, number]] : []),
    ...(counts.desync > 0 ? [['desync', 'Desync', counts.desync] as [StatusFilter, string, number]] : []),
  ];

  const sb = selected ? classifyFlightRecord(selected) : null;
  const sHost = selected ? asString(selected.host || selected.destination, '—') : '';
  const sSrc = selected ? asString(selected.source) : '';
  const sOut = selected ? asString(selected.outbound, 'direct') : '';
  const sOutLbl = selected ? humanizeRouteTag(sOut, asString(selected.outbound_display_name)) : '';
  const sIps = selected ? asArray(selected.resolved_ips).map((v) => asString(v)).filter(Boolean).join(', ') : '';
  const sErrK = selected ? asString(selected.error_kind) : '';
  const sErrD = selected ? asString(selected.error_detail) : '';
  const sRule = selected ? asString(selected.rule) : '';
  const sSt = selected ? asString(selected.status, '—') : '';
  const sStg = selected ? asString(selected.stage) : '';

  const kv: Array<[string, string]> = selected
    ? (
        [
          [tr('Хост', 'Host'), asString(selected.destination) || sHost],
          [tr('Клиент', 'Client'), sSrc || '—'],
          [tr('Вход', 'Inbound'), asString(selected.inbound) || '—'],
          ['User', asString(selected.auth_user)],
          [tr('Маршрут', 'Route'), sOutLbl && sOutLbl !== sOut ? `${sOutLbl} (${sOut})` : sOut],
          [tr('Узел', 'Node'), asString(selected.leaf_outbound)],
          ['Desync', asString(selected.desync_strategy)],
          ['DNS', asString(selected.dns_upstream)],
          ['IP', sIps],
          [tr('Статус', 'Status'), sStg && sStg !== sSt ? `${sSt} · ${sStg}` : sSt],
        ] as Array<[string, string]>
      ).filter(([, v]) => Boolean(v))
    : [];

  return (
    <div class="ty-fl">
      <div class="ty-fl__bar">
        <div class="ty-fl__row">
          {chips.map(([id, label, n]) => (
            <button
              key={id}
              type="button"
              class={`ty-fuzzer-chip ${statusFilter === id ? 'is-active' : ''}`}
              onClick={() => setStatusFilter(id)}
            >
              {label} <span class="ty-mono">{n}</span>
            </button>
          ))}
        </div>
        <span class="ty-muted ty-mono" style={{ fontSize: '11px' }}>
          {`${filtered.length}/${entries.length}${ringTotal > entries.length ? ` (${ringTotal})` : ''}${blkTotal > counts.block ? ` · BLK ${blkTotal}` : ''}`}
        </span>
      </div>

      <div class="ty-fl__row">
        <input
          type="search"
          class="ty-input"
          style={{ flex: '1 1 200px', minWidth: 0 }}
          value={query}
          placeholder={tr('Поиск...', 'Search...')}
          onInput={(e) => setQuery((e.currentTarget as HTMLInputElement).value)}
        />
        {(['all', 'tcp', 'udp'] as const).map((p) => (
          <button
            key={p}
            type="button"
            class={`btn btn-sm ${protoFilter === p ? 'btn-primary' : ''}`}
            onClick={() => setProtoFilter(p)}
          >
            {p === 'all' ? tr('Все', 'All') : p.toUpperCase()}
          </button>
        ))}
        <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void load()}>
          <IconRefresh size={12} />
          {tr('Обновить', 'Refresh')}
        </button>
        <button type="button" class="btn btn-sm" disabled={clearing || !entries.length} onClick={() => void handleClear()}>
          <IconTrash size={12} />
          {tr('Очистить', 'Clear')}
        </button>
      </div>

      <div class="ty-fl__grid">
        <div class="ty-fl__pane ty-fl__list">
          {loading && !entries.length ? (
            <div class="ty-fl__empty">{tr('Загрузка...', 'Loading...')}</div>
          ) : !filtered.length ? (
            <div class="ty-fl__empty">{tr('Журнал бортового самописца пуст', 'Flight recorder log is empty')}</div>
          ) : (
            filtered.map((fl, i) => {
              const key = recKey(fl, i);
              const b = classifyFlightRecord(fl);
              const host = asString(fl.host || fl.destination, '—');
              const out = humanizeRouteTag(asString(fl.outbound, 'direct'), asString(fl.outbound_display_name));
              const leaf = asString(fl.leaf_outbound);
              const src = stripPort(asString(fl.source));
              const bytes = asNumber(fl.download, 0) + asNumber(fl.upload, 0);
              const tag = asString(fl.desync_strategy) ? 'desync · ' : b.kind === 'err' && asString(fl.error_kind) ? `${asString(fl.error_kind)} · ` : '';
              return (
                <button
                  key={key}
                  type="button"
                  class={`ty-fl__item ${selected === fl ? 'is-selected' : ''}`}
                  onClick={() => setSelectedKey(key)}
                >
                  <div class="ty-fl__line">
                    <span class={`tachyon_diag-telemetry__flight-pill ${b.tone}`}>{b.text}</span>
                    <span class="tachyon_diag-telemetry__flight-net">{asString(fl.network, 'tcp').toUpperCase()}</span>
                    <span class="ty-fl__host" title={host}>{host}</span>
                    <span class="ty-fl__dim">{fmtTime(fl.timestamp_ms ?? fl.ts, false)}</span>
                  </div>
                  <div class="ty-fl__line ty-fl__sub">
                    <span class="ty-fl__ell">
                      {`${src ? `${src} → ` : ''}${out}${leaf && leaf !== asString(fl.outbound) && leaf !== out ? ` · ${leaf}` : ''}`}
                    </span>
                    <span class="ty-fl__dim">{`${tag}${asNumber(fl.duration_ms, 0)} ms · ${prettyBytes(bytes)}`}</span>
                  </div>
                </button>
              );
            })
          )}
        </div>

        <div class="ty-fl__pane ty-fl__detail">
          {selected && sb ? (
            <>
              <div class="ty-fl__row">
                <span class={`tachyon_diag-telemetry__flight-pill ${sb.tone}`}>{sb.text}</span>
                <span class="badge badge-off">{asString(selected.network, 'tcp').toUpperCase()}</span>
                {asString(selected.id) && <span class="ty-muted ty-mono">#{asString(selected.id)}</span>}
                <span class="ty-muted ty-mono">{fmtTime(selected.timestamp_ms ?? selected.ts, true)}</span>
              </div>
              <div class="ty-fl__title">{sHost}</div>

              {(sErrK || sErrD) && (
                <div class={`ty-fl__err ${sb.kind === 'block' ? 'is-block' : ''}`}>
                  {sErrK && <strong class="ty-mono">{sErrK}</strong>}
                  {sErrD && <span>{sErrD}</span>}
                </div>
              )}

              <div class="ty-fl__metrics">
                <div><span>Dial</span><strong>{`${asNumber(selected.dial_ms, 0)} ms`}</strong></div>
                <div><span>TTFB</span><strong>{`${asNumber(selected.ttfb_ms, 0)} ms`}</strong></div>
                <div><span>{tr('Время', 'Duration')}</span><strong>{`${asNumber(selected.duration_ms, 0)} ms`}</strong></div>
                <div><span>↓</span><strong>{prettyBytes(asNumber(selected.download, 0))}</strong></div>
                <div><span>↑</span><strong>{prettyBytes(asNumber(selected.upload, 0))}</strong></div>
              </div>

              <div class="ty-fl__kv">
                {kv.map(([k, v]) => (
                  <div key={k} class="ty-fl__kvr">
                    <span class="ty-muted">{k}</span>
                    <span class="ty-mono" style={{ overflowWrap: 'anywhere' }}>{v}</span>
                  </div>
                ))}
              </div>

              {sRule && (
                <div>
                  <div class="ty-muted" style={{ fontSize: '11px', marginBottom: '4px' }}>{tr('Правило', 'Rule')}</div>
                  <pre class="ty-fl__rule">{sRule}</pre>
                </div>
              )}

              <div class="ty-fl__row">
                <button
                  type="button"
                  class="btn btn-sm"
                  onClick={() => openRouteExplainModal({ initialTarget: stripPort(sHost) || sHost, initialClientIp: stripPort(sSrc) || undefined })}
                >
                  <IconRoute size={12} />
                  {tr('Маршрут', 'Route')}
                </button>
                <button type="button" class="btn btn-sm" onClick={() => copyJson(selected)}>
                  <IconCopy size={12} />
                  {tr('Копировать', 'Copy')} JSON
                </button>
              </div>
            </>
          ) : (
            <div class="ty-fl__empty">—</div>
          )}
        </div>
      </div>

      <ModalActions>
        <button
          type="button"
          class="btn btn-sm"
          disabled={!filtered.length}
          onClick={() => downloadBlobFile(toYaml(filtered), 'flight-recorder.yaml', 'text/yaml;charset=utf-8')}
        >
          <IconDownload size={12} />
          {tr('Скачать', 'Download')} YAML
        </button>
        <button type="button" class="btn btn-sm" disabled={!filtered.length} onClick={() => copyJson(filtered)}>
          <IconCopy size={12} />
          {tr('Копировать', 'Copy')}
        </button>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openFlightRecorderModal(options?: FlightRecorderModalOptions): void {
  const modalId = 'tachyon-flight-recorder';
  openModal({
    id: modalId,
    title: tr('Бортовой самописец (Flight Recorder)', 'Flight Recorder'),
    size: 'xl',
    content: <FlightRecorderModalContent modalId={modalId} options={options} />,
  });
}
