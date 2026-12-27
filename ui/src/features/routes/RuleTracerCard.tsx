import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconSearch } from '../../components/Icons';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { asRecord, asString } from '../dashboard/helpers';

export interface RuleTracerCardProps {
  draftCondition?: JsonRecord;
  compact?: boolean;
}

interface TraceItem {
  id: string;
  name: string;
  action?: string;
  dns_server?: string;
  hits: string[];
  exact_match?: boolean;
  unmatched_leaves?: string[];
}

function normalizeTraceList(raw: unknown): TraceItem[] {
  if (!Array.isArray(raw)) return [];
  const out: TraceItem[] = [];
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue;
    const rec = item as JsonRecord;
    out.push({
      id: asString(rec.id),
      name: asString(rec.name || rec.label || rec.id),
      action: asString(rec.action) || undefined,
      dns_server: asString(rec.dns_server) || undefined,
      hits: Array.isArray(rec.hits) ? rec.hits.map((h) => String(h)) : [],
      exact_match: typeof rec.exact_match === 'boolean' ? rec.exact_match : undefined,
      unmatched_leaves: Array.isArray(rec.unmatched_leaves)
        ? rec.unmatched_leaves.map((u) => String(u))
        : undefined,
    });
  }
  return out;
}

export function RuleTracerCard({ draftCondition, compact = false }: RuleTracerCardProps) {
  const [mode, setMode] = useState<'presence' | 'exact'>('presence');
  const [search, setSearch] = useState('');
  const [sourceIp, setSourceIp] = useState('');
  const [sourceMac, setSourceMac] = useState('');
  const [port, setPort] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [result, setResult] = useState<JsonRecord | null>(null);

  const runTrace = async () => {
    const cleanSearch = search.trim();
    const cleanIp = sourceIp.trim();
    const cleanMac = sourceMac.trim();
    const cleanPort = port.trim();
    if (!cleanSearch && !cleanIp && !cleanMac && !cleanPort && !draftCondition) return;
    if (cleanPort) {
      const parsedPort = Number(cleanPort);
      if (!Number.isInteger(parsedPort) || parsedPort < 1 || parsedPort > 65535) {
        setError(tr('Порт должен быть целым числом от 1 до 65535.', 'Port must be an integer between 1 and 65535.'));
        return;
      }
    }

    setLoading(true);
    setError('');
    try {
      const payload: JsonRecord = {
        mode,
        search: cleanSearch || undefined,
        target: cleanSearch || undefined,
        source_ip: cleanIp || undefined,
        client_ip: cleanIp || undefined,
        source_mac: cleanMac || undefined,
        port: cleanPort ? Number(cleanPort) || cleanPort : undefined,
      };
      if (draftCondition) {
        payload.draft_condition = draftCondition;
      }
      const resp = await endpoints.conditions.trace(payload);
      setResult(resp);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setResult(null);
    } finally {
      setLoading(false);
    }
  };

  const winningSection = result?.winning_section ? asRecord(result.winning_section) : null;
  const condList = result
    ? normalizeTraceList(
        mode === 'exact' ? result.exact_conditions : result.presence_conditions,
      )
    : [];
  const secList = result
    ? normalizeTraceList(mode === 'exact' ? result.exact_sections : result.presence_sections)
    : [];
  const dnsSecs = result ? normalizeTraceList(result.dns_sections) : [];
  const steps = Array.isArray(result?.steps) ? result.steps : [];
  const matchedSection = result ? asString(result.matched_section || result.section) : '';
  const outbound = result ? asString(result.outbound || result.action) : '';
  const reason = result ? asString(result.reason || result.matched_rule) : '';

  return (
    <div class="tachyon-studio-panel" data-rule-tracer>
      <div class="tachyon-studio-panel__header-top">
        <div class="tachyon-studio-panel__titles">
          {!compact && (
            <span
              class="ty-muted"
              style={{ fontSize: '10.5px', fontWeight: 600, letterSpacing: '0.06em', textTransform: 'uppercase' }}
            >
              {tr('СИМУЛЯЦИЯ И ПОИСК ПРАВИЛ', 'RULE SIMULATION & SEARCH')}
            </span>
          )}
          <h3 class="tachyon-studio-panel__title" style={{ margin: 0 }}>
            {tr('Двухрежимный трассировщик правил', '2-Mode Rule Tracer')}
          </h3>
        </div>
      </div>

      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
        <div style={{ flex: '1 1 260px' }}>
          <Select
            value={mode}
            onChange={(val) => setMode(val === 'exact' ? 'exact' : 'presence')}
            options={[
              {
                value: 'presence',
                label: tr('1. Где присутствует аргумент?', '1. Where is the argument present?'),
              },
              {
                value: 'exact',
                label: tr('2. Трассировка маршрута (точное совпадение)', '2. Route trace (exact match)'),
              },
            ]}
          />
        </div>
        <input
          type="text"
          class="ty-input"
          data-tracer-search
          style={{ flex: '2 1 240px' }}
          value={search}
          placeholder={tr(
            'Домен, IP/подсеть, MAC или список (youtube.com, 1.1.1.1)',
            'Domain, IP/subnet, MAC, or list (youtube.com, 1.1.1.1)',
          )}
          onInput={(e) => setSearch((e.currentTarget as HTMLInputElement).value)}
        />
      </div>

      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 150px' }}
          value={sourceIp}
          placeholder={tr('IP источника (192.168.1.50)', 'Source IP (192.168.1.50)')}
          onInput={(e) => setSourceIp((e.currentTarget as HTMLInputElement).value)}
        />
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 160px' }}
          value={sourceMac}
          placeholder={tr('MAC (AA:BB:CC:11:22:33)', 'MAC (AA:BB:CC:11:22:33)')}
          onInput={(e) => setSourceMac((e.currentTarget as HTMLInputElement).value)}
        />
        <input
          type="text"
          class="ty-input"
          style={{ width: '110px' }}
          value={port}
          placeholder={tr('Порт (443)', 'Port (443)')}
          onInput={(e) => setPort((e.currentTarget as HTMLInputElement).value)}
        />
        <button
          type="button"
          class="btn btn-primary"
          data-tracer-submit
          disabled={loading}
          onClick={() => void runTrace()}
        >
          <IconSearch size={14} />
          <span>{loading ? tr('Проверка…', 'Tracing…') : tr('Трассировка', 'Trace')}</span>
        </button>
      </div>

      {error && (
        <div
          role="alert"
          style={{
            padding: '8px 10px',
            borderRadius: 'var(--r-btn)',
            background: 'var(--danger-soft)',
            border: '1px solid var(--danger-border)',
            color: 'var(--danger)',
            fontSize: '12px',
          }}
        >
          {error}
        </div>
      )}

      {result && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          {(winningSection && Object.keys(winningSection).length > 0) || matchedSection ? (
            <div
              class="ty-tracer-step"
              style={{
                borderColor: 'var(--accent-ring)',
                background: 'var(--accent-soft)',
                justifyContent: 'space-between',
                flexWrap: 'wrap',
              }}
            >
              <div style={{ fontSize: '12.5px' }}>
                <strong>{tr('Итоговая секция:', 'Matched section:')}</strong>{' '}
                <span>
                  {winningSection && Object.keys(winningSection).length > 0
                    ? `${asString(winningSection.name || winningSection.id)} [${asString(winningSection.action)}]`
                    : `${matchedSection}${outbound ? ` [${outbound}]` : ''}`}
                </span>
              </div>
              {reason && (
                <span class="tachyon-studio-chip" style={{ fontFamily: 'var(--mono)' }}>
                  {reason}
                </span>
              )}
            </div>
          ) : null}

          {condList.length > 0 && (
            <div class="ty-stack" style={{ gap: '4px' }}>
              <strong style={{ fontSize: '12px' }}>
                {tr(`Совпавшие условия (${condList.length})`, `Matched conditions (${condList.length})`)}
              </strong>
              {condList.map((c) => (
                <div key={c.id || c.name} class="ty-tracer-step" style={{ flexDirection: 'column', gap: '2px', fontSize: '12px' }}>
                  <strong>{c.name}</strong>
                  {c.hits.length > 0 && <span class="ty-muted">{c.hits.join(', ')}</span>}
                  {c.exact_match === false && c.unmatched_leaves && c.unmatched_leaves.length > 0 && (
                    <span class="ty-muted">
                      {tr('Требуются операнды:', 'Missing AND operands:')} {c.unmatched_leaves.join(', ')}
                    </span>
                  )}
                </div>
              ))}
            </div>
          )}

          {secList.length > 0 && (
            <div class="ty-stack" style={{ gap: '4px' }}>
              <strong style={{ fontSize: '12px' }}>
                {tr(`Совпавшие секции (${secList.length})`, `Matched sections (${secList.length})`)}
              </strong>
              {secList.map((s) => (
                <div key={s.id || s.name} class="ty-tracer-step" style={{ flexDirection: 'column', gap: '2px', fontSize: '12px' }}>
                  <strong>
                    {s.name} {s.action ? `[${s.action}]` : ''}
                  </strong>
                  {s.hits.length > 0 && <span class="ty-muted">{s.hits.join(', ')}</span>}
                </div>
              ))}
            </div>
          )}

          {dnsSecs.length > 0 && (
            <div class="ty-stack" style={{ gap: '4px' }}>
              <strong style={{ fontSize: '12px' }}>
                {tr(`DNS-секции (${dnsSecs.length})`, `DNS-only sections (${dnsSecs.length})`)}
              </strong>
              {dnsSecs.map((s) => (
                <div key={s.id || s.name} class="ty-tracer-step" style={{ fontSize: '12px' }}>
                  <strong>{s.name}</strong> → <code>{s.dns_server || '—'}</code>
                </div>
              ))}
            </div>
          )}

          {steps.length > 0 && (
            <div class="ty-stack" style={{ gap: '4px' }}>
              <strong style={{ fontSize: '12px' }}>{tr('Шаги проверки', 'Evaluation steps')}</strong>
              {steps.map((step, idx) => {
                const rec = asRecord(step);
                return (
                  <div key={idx} class="ty-tracer-step" style={{ fontSize: '12px', justifyContent: 'space-between' }}>
                    <span>{asString(rec.stage || rec.name || rec.label || JSON.stringify(step))}</span>
                    <span class="tachyon-studio-chip">{asString(rec.result || rec.status || 'ok')}</span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
