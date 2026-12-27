/* @tachyon-full-only:start */
import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { IconCheck, IconGlobe, IconSquare } from '../../../components/Icons';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';
import {
  inspectTargetOptions,
  type FuzzerRuleSection,
  type FuzzerStrategyResult,
} from './fuzzerTypes';

interface InspectorProtocol {
  name: string;
  probability_pct: number;
  transport: string;
  tier: string;
  reason: string;
  hint: string;
}

interface InspectorReport {
  summary: {
    desync_verdict: string;
    verdict_summary: string;
    total_targets: number;
    ok_plain: number;
    solved_by_desync: number;
    needs_tunnel: number;
    skipped_dns: number;
    raw_sockets: boolean;
    mem_available_mb: number;
    routing_mark: string;
    direct_mark_ok: boolean;
    egress_src_ip: string;
  };
  recommendation: {
    quic_action: string;
    primary_strategy: string;
    primary_apply_args: string;
    fallback_strategy: string;
    fallback_apply_args: string;
  };
  recommended_protocols: InspectorProtocol[];
}

function parseReport(raw: unknown): InspectorReport | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = asRecord(raw);
  const sum = asRecord(r.summary);
  const rec = asRecord(r.recommendation);
  if (!asString(sum.desync_verdict)) return null;
  const protosRaw = asArray(r.recommended_protocols ?? r.ranked_protocols ?? rec.protocols);
  return {
    summary: {
      desync_verdict: asString(sum.desync_verdict),
      verdict_summary: asString(sum.verdict_summary),
      total_targets: asNumber(sum.total_targets, 0),
      ok_plain: asNumber(sum.ok_plain, 0),
      solved_by_desync: asNumber(sum.solved_by_desync, 0),
      needs_tunnel: asNumber(sum.needs_tunnel, 0),
      skipped_dns: asNumber(sum.skipped_dns, 0),
      raw_sockets: asBool(sum.raw_sockets, false),
      mem_available_mb: asNumber(sum.mem_available_mb, 0),
      routing_mark: asString(sum.routing_mark),
      direct_mark_ok: sum.direct_mark_ok !== false,
      egress_src_ip: asString(sum.egress_src_ip),
    },
    recommendation: {
      quic_action: asString(rec.quic_action, 'auto'),
      primary_strategy: asString(rec.primary_strategy),
      primary_apply_args: asString(rec.primary_apply_args),
      fallback_strategy: asString(rec.secondary_strategy, asString(rec.fallback_strategy)),
      fallback_apply_args: asString(rec.secondary_apply_args, asString(rec.fallback_apply_args)),
    },
    recommended_protocols: protosRaw.map((item) => {
      const p = asRecord(item);
      return {
        name: asString(p.name, asString(p.protocol, 'Unknown')),
        probability_pct: asNumber(p.probability_pct, asNumber(p.score, 0)),
        transport: asString(p.transport, '—'),
        tier: asString(p.tier, 'good'),
        reason: asString(p.reason),
        hint: asString(p.hint),
      };
    }),
  };
}

function verdictMeta(verdict: string): { label: string; cls: string } {
  switch (verdict) {
    case 'confirmed_100':
      return {
        label: tr('Подтверждено 100% (2/2 прогона)', 'Confirmed 100% (2/2 consecutive runs)'),
        cls: 'ty-verdict-card is-ok',
      };
    case 'partial':
      return {
        label: tr('Частично (часть целей требует туннель)', 'Partial (some targets require tunnel)'),
        cls: 'ty-verdict-card is-warn',
      };
    case 'not_needed':
      return {
        label: tr('Ограничений на чистом TCP не обнаружено', 'No restrictions detected on plain TCP'),
        cls: 'ty-verdict-card',
      };
    case 'impossible_use_tunnel':
      return {
        label: tr('Десинхронизация неэффективна: нужен туннель', 'Desync ineffective: tunnel recommended'),
        cls: 'ty-verdict-card is-danger',
      };
    case 'unconfirmed_need_root':
      return {
        label: tr('Не подтверждено (нет RAW-сокетов)', 'Unconfirmed (RAW sockets unavailable)'),
        cls: 'ty-verdict-card',
      };
    default:
      return { label: verdict, cls: 'ty-verdict-card' };
  }
}

export interface FuzzerPathInspectorTabProps {
  rules: FuzzerRuleSection[];
  selectedRuleSection: string;
  onSelectRuleSection: (id: string) => void;
  hasCustomApply: boolean;
  onApplyStrategy: (item: FuzzerStrategyResult) => Promise<void>;
}

export function FuzzerPathInspectorTab(props: FuzzerPathInspectorTabProps) {
  const [target, setTarget] = useState('youtube_suite');
  const [customDomains, setCustomDomains] = useState('');
  const [verifyKb, setVerifyKb] = useState(64);
  const [brute, setBrute] = useState(false);
  const [probeProtocols, setProbeProtocols] = useState(true);
  const [running, setRunning] = useState(false);
  const [progressLog, setProgressLog] = useState<string[]>([]);
  const [currentLine, setCurrentLine] = useState('');
  const [progressPct, setProgressPct] = useState(0);
  const [error, setError] = useState('');
  const [report, setReport] = useState<InspectorReport | null>(null);

  const timerRef = useRef<number | null>(null);
  const pollingRef = useRef(false);
  const mountedRef = useRef(true);

  const stopPolling = () => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
  };

  const pollOnce = async () => {
    if (!mountedRef.current || pollingRef.current) return;
    pollingRef.current = true;
    try {
      const data = asRecord(await endpoints.fuzzer.inspectStatus());
      if (!mountedRef.current) return;
      const isRun = asBool(data.running, false);
      setRunning(isRun);
      const completed = asNumber(data.completed, 0);
      const total = asNumber(data.total, 0);
      const rawPct = data.progress_pct ?? data.progress;
      const pct =
        rawPct !== undefined && rawPct !== null
          ? asNumber(rawPct, 0)
          : total > 0
            ? Math.round((completed / total) * 100)
            : 0;
      setProgressPct(Math.max(0, Math.min(100, pct)));
      const logs = asArray(data.progress_lines ?? data.log ?? data.logs ?? data.events)
        .map((line) => (typeof line === 'string' ? line : asString(asRecord(line).message)))
        .filter(Boolean);
      const lineText = asString(data.current_line, asString(data.stage_message, asString(data.current_step)));
      setCurrentLine(lineText);
      if (logs.length > 0) setProgressLog(logs);
      else if (lineText) setProgressLog([lineText]);
      const errText = asString(data.error);
      if (errText) setError(errText);
      const nextReport = parseReport(data.report ?? data.result ?? data);
      if (nextReport) setReport(nextReport);
      if (!isRun) stopPolling();
    } catch {
      // Transient status read errors are retried on the next interval.
    } finally {
      pollingRef.current = false;
    }
  };

  useEffect(() => {
    mountedRef.current = true;
    void pollOnce();
    return () => {
      mountedRef.current = false;
      stopPolling();
    };
    // Hydrate last inspector state once on tab mount.
  }, []);

  const handleStart = async () => {
    if (target === 'custom' && !customDomains.trim()) {
      showToast(tr('Укажите хотя бы один домен или URL', 'Please enter at least one domain or URL'), 'error');
      return;
    }
    setError('');
    setRunning(true);
    setProgressLog([]);
    setCurrentLine('');
    setProgressPct(0);
    try {
      const res = asRecord(
        await endpoints.fuzzer.inspectStart({
          target,
          custom_targets: customDomains.trim(),
          brute,
          verify_kb: verifyKb,
          probe_protocols: probeProtocols,
        }),
      );
      if (res.success === false || res.ok === false) {
        setRunning(false);
        const msg = asString(res.error, tr('Ошибка запуска инспектора пути', 'Path Inspector error'));
        setError(msg);
        showToast(msg, 'error');
        return;
      }
      stopPolling();
      timerRef.current = window.setInterval(() => {
        void pollOnce();
      }, 1200);
      await pollOnce();
    } catch (err) {
      setRunning(false);
      const msg = extractErrorMessage(err, tr('Ошибка запуска инспектора пути', 'Path Inspector error'));
      setError(msg);
      showToast(msg, 'error');
    }
  };

  const handleStop = async () => {
    stopPolling();
    try {
      await endpoints.fuzzer.inspectStop();
    } catch {
      // Ignore stop error if already finished.
    }
    setRunning(false);
    await pollOnce();
  };

  const applyInspectorStrategy = async (name: string, args: string) => {
    await props.onApplyStrategy({
      id: `inspect:${name}`,
      name: `Inspector: ${name}`,
      engine: 'desync',
      args,
      success: true,
      ttfb_ms: 0,
      speed_kbps: 0,
      score: 100,
    });
  };

  const presets = inspectTargetOptions();
  const vm = report ? verdictMeta(report.summary.desync_verdict) : null;

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="ty-fuzzer-grid">
        <div class="ty-fuzzer-field">
          <label class="ty-fuzzer-label" for="fz-inspect-target">
            {tr('Целевой набор / сервис', 'Target Ruleset / Service')}
          </label>
          <select
            id="fz-inspect-target"
            class="ty-select"
            value={target}
            onChange={(e) => setTarget((e.currentTarget as HTMLSelectElement).value)}
          >
            {presets.map((p) => (
              <option key={p.value} value={p.value}>
                {p.label}
              </option>
            ))}
          </select>
        </div>

        <div class="ty-fuzzer-field">
          <label class="ty-fuzzer-label" for="fz-inspect-kb">
            {tr('Объём проверочного трафика', 'Verification Payload')}
          </label>
          <select
            id="fz-inspect-kb"
            class="ty-select"
            value={String(verifyKb)}
            onChange={(e) => setVerifyKb(Number((e.currentTarget as HTMLSelectElement).value) || 64)}
          >
            <option value="64">{tr('64 КиБ (быстро, выявляет лимит 16 КиБ)', '64 KiB (Fast, detects 16 KiB cap)')}</option>
            <option value="128">{tr('128 КиБ (сбалансированно)', '128 KiB (Balanced)')}</option>
            <option value="192">{tr('192 КиБ (глубокая проверка потока)', '192 KiB (Deep streaming check)')}</option>
          </select>
        </div>

        {!props.hasCustomApply && (
          <div class="ty-fuzzer-field" style={{ gridColumn: '1 / -1' }}>
            <label class="ty-fuzzer-label" for="fz-inspect-section">
              {tr('Целевая секция (для ручного применения)', 'Target Section (for manual Apply)')}
            </label>
            <select
              id="fz-inspect-section"
              class="ty-select"
              value={props.selectedRuleSection}
              onChange={(e) => props.onSelectRuleSection((e.currentTarget as HTMLSelectElement).value)}
            >
              <option value="">{tr('— Выберите секцию —', '-- Select rule section --')}</option>
              {props.rules.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.label}
                  {r.action ? ` [${r.action}]` : ''}
                </option>
              ))}
            </select>
          </div>
        )}
      </div>

      {target === 'custom' && (
        <input
          type="text"
          class="ty-input mono"
          placeholder="youtube.com, soundcloud.com, aws.amazon.com"
          value={customDomains}
          onInput={(e) => setCustomDomains((e.currentTarget as HTMLInputElement).value)}
        />
      )}

      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '10px' }}>
        <div style={{ display: 'flex', gap: '14px', flexWrap: 'wrap', fontSize: '12px' }}>
          <label style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
            <input type="checkbox" checked={brute} onChange={(e) => setBrute((e.currentTarget as HTMLInputElement).checked)} />
            <span>{tr('Brute mode (все 22 стратегии)', 'Brute mode (test all 22 strategies)')}</span>
          </label>
          <label style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', cursor: 'pointer' }}>
            <input
              type="checkbox"
              checked={probeProtocols}
              onChange={(e) => setProbeProtocols((e.currentTarget as HTMLInputElement).checked)}
            />
            <span>{tr('Ранжировать протоколы туннелей', 'Rank tunnel protocols')}</span>
          </label>
        </div>

        <div style={{ display: 'flex', gap: '8px' }}>
          <button type="button" class="btn btn-primary btn-sm" disabled={running} onClick={() => void handleStart()}>
            <IconGlobe size={13} />
            {tr('Запустить', 'Run Path Inspector')}
          </button>
          <button type="button" class="btn btn-danger btn-sm" disabled={!running} onClick={() => void handleStop()}>
            <IconSquare size={13} />
            {tr('Остановить', 'Stop')}
          </button>
        </div>
      </div>

      {(running || currentLine || progressPct > 0) && (
        <div class="ty-stack" style={{ gap: '4px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: '12px', gap: '8px' }}>
            <span class="ty-muted">{currentLine || (running ? tr('Выполняется...', 'Running...') : '')}</span>
            <span class="ty-tabnum mono">{progressPct}%</span>
          </div>
          {running && (
            <div class="ty-bench-progress" role="progressbar" aria-valuenow={progressPct} aria-valuemin={0} aria-valuemax={100}>
              <div class="ty-bench-progress__fill" style={{ width: `${progressPct}%` }} />
            </div>
          )}
        </div>
      )}

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {progressLog.length > 0 && (
        <pre class="logs-box" style={{ maxHeight: '130px', margin: 0, fontSize: '11.5px' }}>
          {progressLog.join('\n')}
        </pre>
      )}

      {report && vm && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <div class={vm.cls}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '6px' }}>
              <strong style={{ fontSize: '13px' }}>{vm.label}</strong>
              <span class="ty-muted ty-tabnum" style={{ fontSize: '11.5px' }}>
                {tr('Всего', 'Total')}: {report.summary.total_targets} · OK: {report.summary.ok_plain} · Desync:{' '}
                {report.summary.solved_by_desync} · {tr('Туннель', 'Tunnel')}: {report.summary.needs_tunnel} · DNS:{' '}
                {report.summary.skipped_dns}
              </span>
            </div>
            {report.summary.verdict_summary && (
              <div style={{ fontSize: '12px' }}>{report.summary.verdict_summary}</div>
            )}
            <div class="ty-muted" style={{ fontSize: '11.5px' }}>
              QUIC: {report.recommendation.quic_action} ·{' '}
              {report.summary.raw_sockets
                ? tr('RAW-сокеты: доступны', 'RAW sockets: available')
                : tr('RAW-сокеты: недоступны', 'RAW sockets: unavailable')}
              {report.summary.mem_available_mb > 0
                ? ` · ${tr('Свободно ОЗУ', 'Free RAM')}: ${report.summary.mem_available_mb} MiB`
                : ''}
            </div>
            {report.summary.routing_mark && (
              <div style={{ fontSize: '11.5px', color: report.summary.direct_mark_ok ? 'var(--text2)' : 'var(--danger)' }}>
                {report.summary.direct_mark_ok
                  ? `${tr('Прямой WAN-маршрут', 'Direct WAN path')}: ${report.summary.egress_src_ip ? `${report.summary.egress_src_ip} · ` : ''}SO_MARK ${report.summary.routing_mark}`
                  : `${tr('Предупреждение: не удалось применить метку маршрута', 'Direct route warning: failed to apply routing mark')} (${report.summary.routing_mark})`}
              </div>
            )}
          </div>

          {report.recommendation.primary_strategy && report.recommendation.primary_apply_args && (
            <div class="ty-dns-rec-card ty-stack" style={{ gap: '8px' }}>
              <div style={{ fontWeight: 600, fontSize: '12.5px', color: 'var(--ok)' }}>
                {tr('Рекомендуемая стратегия', 'Recommended strategy')}: {report.recommendation.primary_strategy}
              </div>
              <code style={{ fontSize: '11.5px', wordBreak: 'break-all' }}>
                {report.recommendation.primary_apply_args}
              </code>
              <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
                <button
                  type="button"
                  class="btn btn-primary btn-sm"
                  onClick={() =>
                    void applyInspectorStrategy(
                      report.recommendation.primary_strategy,
                      report.recommendation.primary_apply_args,
                    )
                  }
                >
                  <IconCheck size={13} />
                  {tr('Применить основную', 'Apply Primary')}
                </button>
                {report.recommendation.fallback_apply_args && (
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() =>
                      void applyInspectorStrategy(
                        report.recommendation.fallback_strategy || 'secondary',
                        report.recommendation.fallback_apply_args,
                      )
                    }
                  >
                    {tr('Применить резервную', 'Apply Fallback')}
                    {report.recommendation.fallback_strategy
                      ? ` (${report.recommendation.fallback_strategy})`
                      : ''}
                  </button>
                )}
              </div>
            </div>
          )}

          {report.recommended_protocols.length > 0 && (
            <div class="ty-stack" style={{ gap: '6px' }}>
              <b style={{ fontSize: '12px' }}>
                {tr(
                  'Рекомендуемые протоколы туннелей',
                  'Recommended Tunnel Protocols',
                )}
              </b>
              <div class="ty-bench-table-wrap">
                <table class="ty-table">
                  <thead>
                    <tr>
                      <th>{tr('Протокол', 'Protocol')}</th>
                      <th>{tr('Вероятность %', 'Probability %')}</th>
                      <th>{tr('Транспорт', 'Transport')}</th>
                      <th>{tr('Обоснование', 'Reason')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {report.recommended_protocols.map((pr, idx) => (
                      <tr key={`${pr.name}-${idx}`}>
                        <td style={{ fontWeight: 600 }}>{pr.name}</td>
                        <td
                          class="ty-tabnum"
                          style={{
                            fontWeight: 600,
                            color:
                              pr.tier === 'top'
                                ? 'var(--ok)'
                                : pr.tier === 'fallback'
                                  ? 'var(--warn)'
                                  : pr.tier === 'avoid'
                                    ? 'var(--danger)'
                                    : 'var(--accent-text)',
                          }}
                        >
                          {pr.probability_pct}%
                        </td>
                        <td class="mono" style={{ fontSize: '11.5px' }}>
                          {pr.transport}
                        </td>
                        <td style={{ fontSize: '11.5px' }}>
                          <div>{pr.reason}</div>
                          {pr.hint && <div class="ty-muted">{pr.hint}</div>}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
