import { useCallback, useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { IconSettings } from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { draftStore } from '../../../store/draftStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';

export const DEFAULT_DNS_SPEED_DOMAINS: readonly string[] = [
  'google.com',
  'youtube.com',
  'facebook.com',
  'instagram.com',
  'chatgpt.com',
  'x.com',
  'whatsapp.com',
  'reddit.com',
  'wikipedia.org',
  'amazon.com',
  'tiktok.com',
  'pinterest.com',
];

const STORAGE_KEY = 'tachyon-dns-speed-test-domains';

export interface DnsSpeedSample {
  domain: string;
  ok: boolean;
  ms?: number;
  error?: { kind?: string; code?: number };
}

export interface DnsSpeedStats {
  min: number;
  median: number;
  avg: number;
  max: number;
  success: number;
  total: number;
}

export interface DnsSpeedResult {
  server: string;
  stats: DnsSpeedStats;
  samples: DnsSpeedSample[];
}

export interface DnsSpeedSelection {
  protocol: string;
  servers: string[];
  bootstrap_servers?: string[];
  udp_servers?: string[];
}

export function normalizeTestDomains(value: string): string[] {
  const domains: string[] = [];
  for (const raw of String(value || '')
    .split(/[\s,;]+/)
    .filter(Boolean)) {
    let domain = '';
    try {
      const parsed = new URL(raw.includes('://') ? raw : `https://${raw}`);
      if (parsed.username || parsed.password) throw new Error();
      domain = parsed.hostname.toLowerCase().replace(/\.$/, '');
    } catch {
      throw new Error(
        tr(
          'Введите корректные доменные имена (по одному в строке).',
          'Enter valid domain names, one per line.',
        ),
      );
    }
    if (
      domain.length > 253 ||
      !/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(domain) ||
      /^[0-9.]+$/.test(domain) ||
      domain
        .split('.')
        .some(
          (label) =>
            label.length > 63 || label.startsWith('-') || label.endsWith('-'),
        )
    ) {
      throw new Error(
        tr(
          'Введите корректные доменные имена (по одному в строке).',
          'Enter valid domain names, one per line.',
        ),
      );
    }
    if (!domains.includes(domain)) domains.push(domain);
  }
  if (domains.length === 0 || domains.length > 32) {
    throw new Error(
      tr(
        'Укажите от 1 до 32 тестовых доменов.',
        'Choose between 1 and 32 test domains.',
      ),
    );
  }
  return domains;
}

export function formatSpeedMs(value?: number): string {
  if (typeof value === 'number' && Number.isFinite(value) && value >= 0) {
    return `${value.toFixed(2)} ${tr('мс', 'ms')}`;
  }
  return tr('Недоступно', 'Unavailable');
}

function failureLabel(sample: DnsSpeedSample): string {
  const err = sample.error ?? {};
  if (err.kind === 'transport' && err.code === 28) {
    return tr('Таймаут', 'Timeout');
  }
  if (err.kind === 'transport' && err.code === 60) {
    return tr('Ошибка TLS-сертификата', 'TLS certificate error');
  }
  if (err.kind === 'transport') {
    return tr(
      `Ошибка соединения: ${err.code ?? ''}`,
      `Connection error: ${err.code ?? ''}`,
    );
  }
  if (err.kind === 'http') {
    return tr(`HTTP-ошибка: ${err.code ?? ''}`, `HTTP error: ${err.code ?? ''}`);
  }
  if (err.kind === 'dns' && (err.code ?? 0) > 0) {
    return tr(`Ошибка DNS: ${err.code}`, `DNS error: ${err.code}`);
  }
  return tr(
    'Некорректный или пустой ответ DNS',
    'Invalid or missing DNS response',
  );
}

function loadSavedDomains(): string[] {
  try {
    const raw =
      typeof localStorage !== 'undefined'
        ? localStorage.getItem(STORAGE_KEY)
        : null;
    if (raw) {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed)) {
        return normalizeTestDomains(parsed.join('\n'));
      }
    }
  } catch {
    // Keep default list when storage is missing or corrupted.
  }
  return [...DEFAULT_DNS_SPEED_DOMAINS];
}

export function isDnsSpeedProtocolSupported(protocol: string): boolean {
  return (
    protocol === 'doh' ||
    protocol === 'udp' ||
    protocol === 'dot' ||
    protocol === 'doq'
  );
}

function openResultModal(result: DnsSpeedResult): void {
  const { stats, samples, server } = result;
  const modalId = openModal({
    title: tr('Результаты проверки DNS', 'DNS speed test results'),
    size: 'lg',
    content: (
      <div class="ty-stack">
        <p class="mono" style={{ margin: 0, overflowWrap: 'anywhere' }}>
          {server}
        </p>
        <div class="tachyon-dns-speed-stats">
          <div>
            <div class="ty-muted">{tr('Минимум', 'Minimum')}</div>
            <strong class="ty-tabnum">{formatSpeedMs(stats.min)}</strong>
          </div>
          <div>
            <div class="ty-muted">{tr('Медиана', 'Median')}</div>
            <strong class="ty-tabnum">{formatSpeedMs(stats.median)}</strong>
          </div>
          <div>
            <div class="ty-muted">{tr('Среднее', 'Average')}</div>
            <strong class="ty-tabnum">{formatSpeedMs(stats.avg)}</strong>
          </div>
          <div>
            <div class="ty-muted">{tr('Максимум', 'Maximum')}</div>
            <strong class="ty-tabnum">{formatSpeedMs(stats.max)}</strong>
          </div>
        </div>
        <p style={{ margin: 0, fontSize: '13px' }}>
          {tr(
            `Успешных запросов: ${stats.success} / ${stats.total}`,
            `Successful queries: ${stats.success} / ${stats.total}`,
          )}
        </p>
        <p class="ty-muted" style={{ margin: 0, fontSize: '12px' }}>
          {tr(
            'Неудачные запросы учитываются как 5000 мс в статистике. Все измерения выполняются с роутера.',
            'Failed queries count as 5000 ms in statistics. All times are measured from the router.',
          )}
        </p>
        <div class="tbl-wrap">
          <table class="tachyon-dns-speed-results">
            <thead>
              <tr>
                <th scope="col">{tr('Домен', 'Domain')}</th>
                <th scope="col" style={{ textAlign: 'right', width: '96px' }}>
                  {tr('Пинг', 'Ping')}
                </th>
              </tr>
            </thead>
            <tbody>
              {samples.map((sample) => (
                <tr key={sample.domain}>
                  <td style={{ overflowWrap: 'anywhere', wordBreak: 'break-word' }}>{sample.domain}</td>
                  <td style={{ textAlign: 'right', overflowWrap: 'anywhere', width: '96px' }}>
                    {sample.ok ? formatSpeedMs(sample.ms) : failureLabel(sample)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <ModalActions>
          <button type="button" class="btn" onClick={() => closeModal(modalId)}>
            {tr('Закрыть', 'Close')}
          </button>
        </ModalActions>
      </div>
    ),
  });
}

function DomainsEditorModal({
  initialDomains,
  onSave,
  onClose,
}: {
  initialDomains: string[];
  onSave: (domains: string[]) => void;
  onClose: () => void;
}) {
  const [text, setText] = useState(initialDomains.join('\n'));
  const [error, setError] = useState<string | null>(null);

  return (
    <div class="ty-stack">
      <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
        {tr(
          'По одному домену в строке. Список сохраняется в этом браузере и не меняет маршрутизацию DNS.',
          'One domain per line. Saved in this browser without changing DNS routing.',
        )}
      </p>
      <textarea
        class="ty-textarea mono"
        rows={12}
        value={text}
        aria-label={tr('Домены для проверки', 'Test domains')}
        spellcheck={false}
        onInput={(e) => {
          setText((e.currentTarget as HTMLTextAreaElement).value);
          if (error) setError(null);
        }}
      />
      {error && (
        <p style={{ margin: 0, color: 'var(--bad)', fontSize: '12.5px' }} role="alert">
          {error}
        </p>
      )}
      <ModalActions>
        <button
          type="button"
          class="btn"
          onClick={() => setText(DEFAULT_DNS_SPEED_DOMAINS.join('\n'))}
        >
          {tr('Сбросить', 'Reset')}
        </button>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          onClick={() => {
            try {
              const next = normalizeTestDomains(text);
              onSave(next);
              onClose();
            } catch (err) {
              setError(err instanceof Error ? err.message : String(err));
            }
          }}
        >
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}

export function useDnsSpeedTestController(
  getSelection: () => DnsSpeedSelection,
) {
  const [domains, setDomains] = useState<string[]>(() => loadSavedDomains());
  const [results, setResults] = useState<Map<string, DnsSpeedResult>>(
    () => new Map(),
  );
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState(0);
  const [statusText, setStatusText] = useState('');

  const domainsRef = useRef(domains);
  domainsRef.current = domains;
  const getSelectionRef = useRef(getSelection);
  getSelectionRef.current = getSelection;
  const timerRef = useRef<number | null>(null);
  const jobIdRef = useRef<string | null>(null);
  const genRef = useRef(0);
  const mountedRef = useRef(true);

  const stopTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const poll = useCallback(async () => {
    stopTimer();
    const myGen = genRef.current;
    try {
      const state = await endpoints.dns.speedTestStatus();
      if (!mountedRef.current || myGen !== genRef.current) return;
      if (jobIdRef.current && state.id && state.id !== jobIdRef.current) {
        setStatusText(
          tr(
            'Результаты проверки изменились. Запустите тест повторно.',
            'DNS speed test results changed. Run the test again.',
          ),
        );
        setRunning(false);
        return;
      }
      const stateDomains = Array.isArray(state.domains)
        ? (state.domains as string[])
        : [];
      if (JSON.stringify(stateDomains) === JSON.stringify(domainsRef.current)) {
        const nextMap = new Map<string, DnsSpeedResult>();
        const list = Array.isArray(state.results)
          ? (state.results as DnsSpeedResult[])
          : [];
        for (const item of list) {
          if (item && typeof item.server === 'string') {
            nextMap.set(item.server, item);
          }
        }
        setResults(nextMap);
      } else {
        setResults(new Map());
      }
      const isRunning = Boolean(state.running);
      const pct = Number(state.progress ?? 0);
      setRunning(isRunning);
      setProgress(pct);
      if (isRunning) {
        jobIdRef.current = String(state.id ?? '') || jobIdRef.current;
        setStatusText(
          `${tr('Проверка выбранных DNS…', 'Testing selected DNS…')} ${pct}%`,
        );
        timerRef.current = window.setTimeout(() => {
          void poll();
        }, 1000);
      } else if (state.error) {
        setStatusText(tr('Ошибка проверки скорости DNS.', 'DNS speed test failed.'));
      } else {
        setStatusText('');
      }
    } catch (err) {
      if (!mountedRef.current || myGen !== genRef.current) return;
      setRunning(false);
      setStatusText(
        err instanceof Error
          ? err.message
          : tr('Не удалось прочитать результаты проверки.', 'Unable to read DNS speed test results.'),
      );
    }
  }, [stopTimer]);

  useEffect(() => {
    mountedRef.current = true;
    void poll();
    return () => {
      mountedRef.current = false;
      stopTimer();
    };
  }, [poll, stopTimer]);

  const startTest = useCallback(async () => {
    const selected = getSelectionRef.current();
    const hasUdp = Array.isArray(selected.udp_servers) && selected.udp_servers.length > 0;
    const supported = isDnsSpeedProtocolSupported(selected.protocol);
    if (running || (!supported && !hasUdp)) return;

    const mainServers = supported
      ? Array.from(
          new Set(selected.servers.map((s) => s.trim()).filter(Boolean)),
        )
      : [];
    const udpServers = Array.from(
      new Set(
        [
          ...(selected.bootstrap_servers ?? []),
          ...(selected.udp_servers ?? []),
        ]
          .map((s) => s.trim())
          .filter(Boolean),
      ),
    );
    const totalCount = mainServers.length + udpServers.length;

    if (totalCount === 0 || totalCount > 24) {
      setStatusText(
        tr(
          'Выберите от 1 до 24 DNS-серверов.',
          'Choose between 1 and 24 DNS servers.',
        ),
      );
      return;
    }

    const payload = supported
      ? {
          protocol: selected.protocol,
          servers: mainServers,
          udp_servers: udpServers,
          domains: domainsRef.current,
        }
      : {
          protocol: 'udp',
          servers: udpServers,
          domains: domainsRef.current,
        };

    genRef.current += 1;
    setRunning(true);
    setProgress(0);
    setResults(new Map());
    setStatusText(tr('Проверка выбранных DNS…', 'Testing selected DNS…'));

    try {
      const resp = await endpoints.dns.speedTestStart(payload);
      if (resp.ok === false || resp.success === false) {
        throw new Error(
          String(resp.error ?? tr('Ошибка запуска теста DNS', 'Failed to start DNS test')),
        );
      }
      jobIdRef.current = String(resp.id ?? '');
      stopTimer();
      await poll();
    } catch (err) {
      setRunning(false);
      setStatusText(
        err instanceof Error ? err.message : tr('Ошибка теста DNS', 'DNS test failed'),
      );
    }
  }, [poll, running, stopTimer]);

  const openDomainsModal = useCallback(() => {
    let createdId = '';
    createdId = openModal({
      title: tr('Домены для проверки', 'Test domains'),
      size: 'md',
      content: (
        <DomainsEditorModal
          initialDomains={domainsRef.current}
          onClose={() => {
            if (createdId) closeModal(createdId);
          }}
          onSave={(next) => {
            if (JSON.stringify(next) !== JSON.stringify(domainsRef.current)) {
              setResults(new Map());
            }
            setDomains(next);
            domainsRef.current = next;
            try {
              localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
            } catch {
              // Session-only fallback.
            }
          }}
        />
      ),
    });
  }, []);

  const renderPingPill = useCallback(
    (server: string) => {
      const result = results.get(server);
      const label = result
        ? result.stats.success > 0
          ? formatSpeedMs(result.stats.median)
          : tr('Недоступно', 'Unavailable')
        : '—';
      const title = result
        ? tr(
            `Медиана; успешных запросов: ${result.stats.success} / ${result.stats.total}. Нажмите для деталей.`,
            `Median; successful queries: ${result.stats.success} / ${result.stats.total}. Click for details.`,
          )
        : tr(
            'Запустите тест скорости DNS, чтобы увидеть результаты.',
            'Run the DNS speed test to see results.',
          );
      return (
        <button
          type="button"
          class="btn btn-sm tachyon-dns-speed-value"
          disabled={!result}
          title={title}
          aria-label={
            result
              ? `${tr('Результаты проверки DNS', 'DNS speed test results')}: ${server}, ${label}`
              : title
          }
          onClick={(e) => {
            e.preventDefault();
            e.stopPropagation();
            if (result) openResultModal(result);
          }}
        >
          {label}
        </button>
      );
    },
    [results],
  );

  return {
    domains,
    results,
    running,
    progress,
    statusText,
    startTest,
    openDomainsModal,
    renderPingPill,
  };
}

export function DnsSpeedTestToolbar({
  running,
  canRun,
  statusText,
  onRun,
  onConfigureDomains,
}: {
  running: boolean;
  canRun: boolean;
  statusText: string;
  onRun: () => void;
  onConfigureDomains: () => void;
}) {
  return (
    <div class="tachyon-dns-speed-toolbar">
      <button
        type="button"
        class="btn btn-primary btn-sm"
        disabled={running || !canRun}
        onClick={onRun}
      >
        {tr('Протестировать скорость DNS', 'Test DNS speed')}
      </button>
      <button
        type="button"
        class="btn btn-sm"
        disabled={running}
        title={tr('Домены для проверки', 'Test domains')}
        aria-label={tr('Домены для проверки', 'Test domains')}
        onClick={onConfigureDomains}
      >
        <IconSettings size={14} />
      </button>
      <span role="status" aria-live="polite" class="ty-muted" style={{ fontSize: '12px' }}>
        {statusText ||
          (!canRun
            ? tr(
                'Поддерживаются протоколы DoH, DoT, DoQ и UDP.',
                'Supports DoH, DoT, DoQ, and UDP DNS servers.',
              )
            : '')}
      </span>
    </div>
  );
}

interface BenchmarkEntry {
  name?: string;
  server?: string;
  url?: string;
  protocol?: string;
  type?: string;
  latency_ms?: number;
  rtt_ms?: number;
  loss?: number;
  ok?: boolean;
}

export function DnsBenchmarkButton() {
  const [busy, setBusy] = useState(false);

  const handleRun = async () => {
    setBusy(true);
    try {
      const resp = await endpoints.dns.benchmark({});
      const rows = (
        Array.isArray(resp.results)
          ? resp.results
          : Array.isArray(resp.servers)
            ? resp.servers
            : []
      ) as BenchmarkEntry[];
      const modalId = openModal({
        title: tr('Результаты бенчмарка DNS', 'DNS Benchmark Results'),
        size: 'lg',
        content: (
          <div class="ty-stack">
            {rows.length === 0 ? (
              <p class="ty-muted" style={{ margin: 0 }}>
                {tr('Серверы не вернули данных бенчмарка.', 'No benchmark results returned.')}
              </p>
            ) : (
              <div class="tbl-wrap">
                <table class="tachyon-dns-speed-results">
                  <thead>
                    <tr>
                      <th>{tr('Сервер', 'Server')}</th>
                      <th style={{ width: '72px' }}>{tr('Тип', 'Type')}</th>
                      <th style={{ width: '96px' }}>{tr('Задержка', 'Latency')}</th>
                      <th style={{ textAlign: 'right', width: '108px' }}>{tr('Действие', 'Action')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((row, idx) => {
                      const addr = String(row.server ?? row.url ?? row.name ?? '');
                      const proto = String(row.protocol ?? row.type ?? 'doh').toLowerCase();
                      const ms = row.latency_ms ?? row.rtt_ms;
                      return (
                        <tr key={`${addr}-${idx}`}>
                          <td class="mono" style={{ overflowWrap: 'anywhere', wordBreak: 'break-word' }}>
                            {addr}
                          </td>
                          <td>{proto.toUpperCase()}</td>
                          <td class="ty-tabnum">{formatSpeedMs(ms)}</td>
                          <td style={{ textAlign: 'right' }}>
                            <button
                              type="button"
                              class="btn btn-sm"
                              onClick={() => {
                                if (!addr) return;
                                draftStore.setField('settings', 'dns_type', proto);
                                draftStore.setField('settings', 'dns_servers', [addr]);
                                showToast(tr(
                                    `Выбран DNS ${addr} (нажмите «Сохранить и применить»).`,
                                    `Selected DNS ${addr} (click Save & Apply).`,
                                  ), 'success');
                                closeModal(modalId);
                              }}
                            >
                              {tr('Применить', 'Apply')}
                            </button>
                          </td>
                        </tr>
                      );
                    })}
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
        ),
      });
    } catch (err) {
      showToast(err instanceof Error
            ? err.message
            : tr('Ошибка бенчмарка DNS', 'DNS benchmark failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void handleRun()}>
        {busy
          ? tr('Выполняется проверка…', 'Running benchmark…')
          : tr('Запустить бенчмарк DNS', 'Run DNS Benchmark')}
      </button>
    </div>
  );
}
