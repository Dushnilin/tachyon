import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import {
  IconCopy,
  IconGlobe,
  IconRefresh,
  IconShield,
  IconTrash,
  IconZap,
} from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import {
  asString,
  buildDashboardSections,
  DEFAULT_SECTION_TYPE_FILTER,
  formatCompactCount,
  latencyTone,
  parseConnectionsSnapshot,
  saveSectionTypeFilter,
  type AdblockPeriod,
  type AdblockStats,
  type DashboardSectionItem,
  type DashboardSectionTypeFilter,
  type ServerInboundItem,
} from './helpers';
/* @tachyon-full-only:start */
import { qrSvgDataUri } from '../../helpers/qr';
/* @tachyon-full-only:end */

interface SectionTypeDef {
  id: keyof DashboardSectionTypeFilter;
  titleRu: string;
  titleEn: string;
  descRu: string;
  descEn: string;
}

const SECTION_TYPE_DEFS: SectionTypeDef[] = [
  { id: 'proxy', titleRu: 'Прокси и туннели', titleEn: 'Proxy & Tunnels', descRu: 'Внешние серверы (VLESS, Trojan, SS, WG, Hysteria2).', descEn: 'External outbound proxies.' },
  { id: 'dpi', titleRu: 'Десинхронизация (Desync)', titleEn: 'Desync', descRu: 'Локальная фрагментация пакетов в Tachyon Core.', descEn: 'Native packet desync.' },
  { id: 'dns', titleRu: 'DNS-маршрутизация', titleEn: 'DNS Routing', descRu: 'Отдельные DoH/DoT/UDP резолверы.', descEn: 'Targeted DNS resolvers.' },
  { id: 'direct', titleRu: 'Прямой выход (WAN)', titleEn: 'Direct WAN', descRu: 'Трафик напрямую мимо прокси.', descEn: 'Direct traffic bypassing proxy.' },
  { id: 'block', titleRu: 'Блокировка (Reject)', titleEn: 'Block (Reject)', descRu: 'Отклонение совпадающего трафика.', descEn: 'Reject matching traffic.' },
];

function SectionTypesModal({
  initialFilter,
  onChange,
}: {
  initialFilter: DashboardSectionTypeFilter;
  onChange: (next: DashboardSectionTypeFilter) => void;
}) {
  const [filter, setFilter] = useState<DashboardSectionTypeFilter>(initialFilter);

  const toggle = (id: keyof DashboardSectionTypeFilter) => {
    const next = { ...filter, [id]: !filter[id] };
    setFilter(next);
    saveSectionTypeFilter(next);
    onChange(next);
  };

  return (
    <div class="ty-stack">
      <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
        {tr('Категории секций для отображения на дашборде.', 'Visible section categories.')}
      </p>

      <div class="tachyon-modal-list">
        {SECTION_TYPE_DEFS.map((def) => {
          const active = Boolean(filter[def.id]);
          return (
            <div key={def.id} class={`tachyon-section-type-card${active ? ' is-active' : ''}`}>
              <div class="tachyon-section-type-card__info">
                <span class="tachyon-section-icon is-proxy">
                  {def.id === 'dpi' ? (
                    <IconZap size={14} />
                  ) : def.id === 'dns' || def.id === 'direct' ? (
                    <IconGlobe size={14} />
                  ) : (
                    <IconShield size={14} />
                  )}
                </span>
                <div class="tachyon-section-type-card__text">
                  <div class="ty-row">
                    <strong>{tr(def.titleRu, def.titleEn)}</strong>
                    <span class={`badge ${active ? 'badge-ok' : 'badge-off'}`}>
                      {active ? tr('Включено', 'Enabled') : tr('Скрыто', 'Hidden')}
                    </span>
                  </div>
                  <div class="ty-muted" style={{ fontSize: '12px' }}>
                    {tr(def.descRu, def.descEn)}
                  </div>
                </div>
              </div>
              <Switch checked={active} onChange={() => toggle(def.id)} />
            </div>
          );
        })}
      </div>

      <ModalActions>
        <button
          type="button"
          class="btn"
          onClick={() => {
            const def = { ...DEFAULT_SECTION_TYPE_FILTER };
            setFilter(def);
            saveSectionTypeFilter(def);
            onChange(def);
          }}
        >
          {tr('По умолчанию', 'Reset to Default')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          onClick={() => closeModal('section-types')}
        >
          {tr('Готово', 'Done')}
        </button>
      </ModalActions>
    </div>
  );
}

function NodeDetailsModal({
  modalId,
  section,
  isPriority,
  onSelectNode,
  onTestLatency,
}: {
  modalId: string;
  section: DashboardSectionItem;
  isPriority: boolean;
  onSelectNode: (sectionId: string, tag: string) => Promise<void>;
  onTestLatency: (tag: string) => Promise<number>;
}) {
  const [members, setMembers] = useState(section.members);
  const [selectedTag, setSelectedTag] = useState(section.activeTag);
  const [busyTag, setBusyTag] = useState<string | null>(null);
  const [probing, setProbing] = useState(false);
  const [refreshingSubs, setRefreshingSubs] = useState(false);
  const [pinDomain, setPinDomain] = useState('');
  const [pinTag, setPinTag] = useState(section.activeTag || section.members[0]?.tag || '');
  /* @tachyon-full-only:start */
  const [tempTtlMins, setTempTtlMins] = useState('30');
  /* @tachyon-full-only:end */
  const [prefixBg, setPrefixBg] = useState(() => {
    const rawList = Array.isArray(appStore.getState().store?.sections)
      ? (appStore.getState().store?.sections as JsonRecord[])
      : [];
    const found = rawList.find((s) => asString(s.id) === section.id);
    return asString(found?.prefix_bg, '#2563eb');
  });
  const [prefixColor, setPrefixColor] = useState(() => {
    const rawList = Array.isArray(appStore.getState().store?.sections)
      ? (appStore.getState().store?.sections as JsonRecord[])
      : [];
    const found = rawList.find((s) => asString(s.id) === section.id);
    return asString(found?.prefix_color, '#ffffff');
  });

  const getRawSection = (): JsonRecord | null => {
    const rawList = appStore.getState().store?.sections;
    return (Array.isArray(rawList) ? (rawList as JsonRecord[]) : []).find((s) => asString(s.id) === section.id) ?? null;
  };

  const runAction = async (fn: () => Promise<void>, okMsg: string) => {
    try {
      await fn();
      showToast(okMsg, 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка', 'Error'), 'error');
    }
  };

  const handleRefreshSubs = async () => {
    setRefreshingSubs(true);
    await runAction(async () => {
      await endpoints.sources.refresh({});
      const freshStore = await endpoints.store.get();
      appStore.setState({ store: freshStore });
      const rebuilt = buildDashboardSections(freshStore, null, parseConnectionsSnapshot(null, freshStore, {}), new Map(), new Map(), {}).find((s) => s.id === section.id);
      if (rebuilt) setMembers(rebuilt.members);
    }, tr('Подписки обновлены', 'Subscriptions refreshed'));
    setRefreshingSubs(false);
  };

  const handlePinDomain = () => {
    const dom = pinDomain.trim().toLowerCase();
    const target = (pinTag || selectedTag || members[0]?.tag || '').trim();
    const raw = getRawSection();
    if (!dom || !target || !raw) return;
    const rules = (Array.isArray(raw.server_domain_rules) ? raw.server_domain_rules : [])
      .map((x) => asString(x).trim())
      .filter(Boolean);
    const out: string[] = [];
    let found = false;
    for (const r of rules) {
      const i = r.indexOf('=');
      if (i < 0) continue;
      const t = r.slice(0, i).trim();
      const ds = r.slice(i + 1).split(/[,\s]+/).map((d) => d.trim()).filter((d) => d && d.toLowerCase() !== dom);
      if (t === target) {
        ds.push(dom);
        found = true;
      }
      if (ds.length > 0) out.push(`${t}=${ds.join(', ')}`);
    }
    if (!found) out.push(`${target}=${dom}`);
    void runAction(async () => {
      await endpoints.sections.save({ ...raw, server_domain_rules: out });
      appStore.setState({ store: await endpoints.store.get() });
      setPinDomain('');
    }, `${target}=${dom}`);
  };

  /* @tachyon-full-only:start */
  const handleTempOverride = (tag: string) => {
    const mins = Math.max(1, Math.min(1440, Number(tempTtlMins) || 30));
    void runAction(
      () =>
        endpoints.sections.setTempOverride({
          section_id: section.id,
          target_tag: tag,
          ttl_secs: mins * 60,
          reason: 'dashboard_inspector',
        }).then(() => undefined),
      `Override: ${mins}m`,
    );
  };
  /* @tachyon-full-only:end */

  const handleSaveBadgeColors = () => {
    const raw = getRawSection();
    if (!raw) return;
    void runAction(async () => {
      await endpoints.sections.save({ ...raw, prefix_bg: prefixBg, prefix_color: prefixColor });
      appStore.setState({ store: await endpoints.store.get() });
    }, tr('Цвет обновлён', 'Color updated'));
  };

  const sorted = isPriority
    ? [...members].sort((a, b) => (a.level ?? 0) - (b.level ?? 0))
    : [...members].sort((a, b) => {
        if (a.latencyMs > 0 && b.latencyMs > 0) return a.latencyMs - b.latencyMs;
        if (a.latencyMs > 0) return -1;
        if (b.latencyMs > 0) return 1;
        return a.label.localeCompare(b.label);
      });

  const handleSelect = async (tag: string) => {
    setBusyTag(tag);
    try {
      await onSelectNode(section.id, tag);
      setSelectedTag(tag);
      setMembers((prev) => prev.map((m) => ({ ...m, active: m.tag === tag })));
    } finally {
      setBusyTag(null);
    }
  };

  const handleProbeAll = async () => {
    setProbing(true);
    try {
      const next = await Promise.all(
        members.map(async (m) => {
          const delay = await onTestLatency(m.tag);
          return delay > 0 ? { ...m, latencyMs: delay } : m;
        }),
      );
      setMembers(next);
    } finally {
      setProbing(false);
    }
  };

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
        <span class="ty-muted" style={{ fontSize: '12.5px' }}>
          {isPriority
            ? tr('Выбор по уровням приоритета.', 'Priority failover levels.')
            : tr('Автовыбор по задержке.', 'Lowest latency selection.')}
        </span>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <button type="button" class="btn btn-sm" disabled={refreshingSubs} onClick={() => void handleRefreshSubs()}>
            <IconRefresh size={13} className={refreshingSubs ? 'ty-spin' : undefined} />
            <span>{tr('Обновить подписки', 'Refresh subs')}</span>
          </button>
          <button type="button" class="btn btn-sm" disabled={probing} onClick={handleProbeAll}>
            <IconRefresh size={13} className={probing ? 'ty-spin' : undefined} />
            <span>{probing ? tr('Проверка...', 'Testing...') : tr('Проверить задержку', 'Test latency')}</span>
          </button>
        </div>
      </div>

      {sorted.length === 0 ? (
        <div class="ty-muted" style={{ fontSize: '12.5px' }}>
          {tr('В этой секции нет доступных узлов.', 'No nodes configured in this section.')}
        </div>
      ) : (
        <div class="table-wrap">
          <table class="ty-table">
            <thead>
              <tr>
                {isPriority && <th>{tr('Уровень', 'Level')}</th>}
                <th>{tr('Узел', 'Node')}</th>
                <th>{tr('Протокол', 'Protocol')}</th>
                <th>{tr('Задержка', 'Latency')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {sorted.map((member) => {
                const isActive = member.tag === selectedTag;
                const tone = latencyTone(member.latencyMs);
                return (
                  <tr
                    key={member.tag}
                    class={isActive ? 'tachyon_dashboard-page__outbound-grid__item--selected' : undefined}
                    style={{ position: isActive ? 'relative' : undefined }}
                  >
                    {isPriority && (
                      <td>
                        <span class="badge badge-proto tabnum">L{member.level ?? 1}</span>
                      </td>
                    )}
                    <td style={{ position: 'relative' }}>
                      {isActive && (
                        <svg
                          class="tachyon_dashboard-page__outbound-grid__item__snake"
                          viewBox="0 0 100 100"
                          preserveAspectRatio="none"
                          aria-hidden="true"
                        >
                          <rect x="1" y="1" width="98" height="98" rx="4" fill="none" pathLength={100} />
                        </svg>
                      )}
                      <div class="ty-row">
                        <span class={`tachyon-status-dot ${isActive ? 'is-ok' : ''}`} />
                        <strong>{member.label}</strong>
                      </div>
                    </td>
                    <td>
                      <span class="badge badge-proto">
                        {[member.protocol, member.transport].filter(Boolean).join(' ')}
                      </span>
                    </td>
                    <td>
                      <span
                        class={`badge tabnum ${
                          tone === 'ok'
                            ? 'badge-ok'
                            : tone === 'warn'
                              ? 'badge-warn'
                              : tone === 'danger'
                                ? 'badge-danger'
                                : 'badge-off'
                        }`}
                      >
                        {member.latencyMs > 0 ? `${member.latencyMs} ms` : '—'}
                      </span>
                    </td>
                    <td style={{ textAlign: 'right' }}>
                      <div class="ty-row" style={{ justifyContent: 'flex-end', gap: '4px' }}>
                        <button
                          type="button"
                          class={`btn btn-sm${isActive ? ' btn-primary' : ''}`}
                          disabled={isActive || busyTag === member.tag}
                          onClick={() => void handleSelect(member.tag)}
                        >
                          {isActive
                            ? tr('Активен', 'Active')
                            : busyTag === member.tag
                              ? '...'
                              : tr('Выбрать', 'Select')}
                        </button>
                        {/* @tachyon-full-only:start */}
                        <button
                          type="button"
                          class="btn btn-sm"
                          data-temp-override-btn={member.tag}
                          title={tr('Временное переопределение', 'Temporary override')}
                          onClick={() => void handleTempOverride(member.tag)}
                        >
                          {tempTtlMins}m
                        </button>
                        {/* @tachyon-full-only:end */}
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      <div class="tachyon-inspector-tools">
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <input
            class="ty-input mono"
            style={{ flex: '1 1 160px', minHeight: '30px' }}
            placeholder="example.com"
            value={pinDomain}
            onInput={(ev) => setPinDomain((ev.currentTarget as HTMLInputElement).value)}
          />
          <select class="ty-select" style={{ width: 'auto', minHeight: '30px' }} value={pinTag} onChange={(ev) => setPinTag((ev.currentTarget as HTMLSelectElement).value)}>
            {sorted.map((m) => <option key={m.tag} value={m.tag}>{m.label}</option>)}
          </select>
          <button type="button" class="btn btn-sm" disabled={!pinDomain.trim() || !pinTag} onClick={() => void handlePinDomain()}>
            {tr('Закрепить', 'Pin')}
          </button>
        </div>
        <div class="ty-row" style={{ justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
          {/* @tachyon-full-only:start */}
          <label class="ty-row" style={{ gap: '6px', fontSize: '12px' }}>
            <span class="ty-muted">TTL (m):</span>
            <input type="number" class="ty-input tabnum" style={{ width: '64px', minHeight: '28px' }} min={1} max={1440} value={tempTtlMins} onInput={(ev) => setTempTtlMins((ev.currentTarget as HTMLInputElement).value)} />
          </label>
          {/* @tachyon-full-only:end */}
          <div class="ty-row" style={{ gap: '6px', fontSize: '12px' }}>
            <input type="color" value={prefixBg} onInput={(ev) => setPrefixBg((ev.currentTarget as HTMLInputElement).value)} />
            <input type="color" value={prefixColor} onInput={(ev) => setPrefixColor((ev.currentTarget as HTMLInputElement).value)} />
            <button type="button" class="btn btn-sm" onClick={() => void handleSaveBadgeColors()}>{tr('Цвет', 'Color')}</button>
          </div>
        </div>
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

function AdguardJournalModal({
  stats,
  period,
  onCleared,
}: {
  stats: AdblockStats;
  period: AdblockPeriod;
  onCleared: () => void;
}) {
  const [clearing, setClearing] = useState(false);

  const handleClear = async () => {
    setClearing(true);
    try {
      await endpoints.dns.clearBlockStats();
      showToast(tr('Журнал блокировок очищен', 'Block log cleared'), 'success');
      onCleared();
      closeModal('adguard-journal');
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось очистить журнал', 'Failed to clear log'),
        'error',
      );
    } finally {
      setClearing(false);
    }
  };

  return (
    <div class="ty-stack">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
        <span class="badge badge-proto tabnum">
          {tr('Период', 'Period')}: {period} • {formatCompactCount(stats.total_blocked)}{' '}
          {tr('событий', 'events')}
        </span>
        <button
          type="button"
          class="btn btn-sm btn-danger"
          disabled={clearing || stats.disabled}
          onClick={() => void handleClear()}
        >
          <IconTrash size={13} />
          <span>{clearing ? tr('Очистка...', 'Clearing...') : tr('Очистить журнал', 'Clear log')}</span>
        </button>
      </div>

      {stats.top_domains.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <div class="card-title" style={{ marginBottom: 0 }}>
            {tr('Топ заблокированных доменов', 'Top blocked domains')}
          </div>
          <div class="table-wrap">
            <table class="ty-table">
              <thead>
                <tr>
                  <th>{tr('Домен', 'Domain')}</th>
                  <th>{tr('Источник', 'Source')}</th>
                  <th style={{ textAlign: 'right' }}>{tr('Кол-во', 'Count')}</th>
                </tr>
              </thead>
              <tbody>
                {stats.top_domains.slice(0, 10).map((d) => (
                  <tr key={d.domain}>
                    <td class="mono">{d.domain}</td>
                    <td>{d.list_source || '—'}</td>
                    <td class="tabnum" style={{ textAlign: 'right' }}>
                      {formatCompactCount(d.count)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}

      <div class="ty-stack" style={{ gap: '6px' }}>
        <div class="card-title" style={{ marginBottom: 0 }}>
          {tr('Последние события', 'Recent events')}
        </div>
        {stats.recent_events.length === 0 ? (
          <div class="ty-muted" style={{ fontSize: '12.5px' }}>
            {tr('Нет записей за выбранный период.', 'No log entries for this period.')}
          </div>
        ) : (
          <div class="table-wrap">
            <table class="ty-table">
              <thead>
                <tr>
                  <th>{tr('Клиент', 'Client')}</th>
                  <th>{tr('Домен', 'Domain')}</th>
                  <th>{tr('Правило', 'Rule')}</th>
                </tr>
              </thead>
              <tbody>
                {stats.recent_events.slice(0, 20).map((ev, idx) => (
                  <tr key={`${ev.domain}-${idx}`}>
                    <td>{ev.client_name || ev.client_ip}</td>
                    <td class="mono">{ev.domain}</td>
                    <td class="mono ty-muted">{ev.matched_rule || ev.list_source || '—'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal('adguard-journal')}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

/* @tachyon-full-only:start */
function ServerShareQrModal({ server }: { server: ServerInboundItem }) {
  const [loading, setLoading] = useState(true);
  const [uri, setUri] = useState('');
  const [subUrl, setSubUrl] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError('');
    endpoints.servers
      .share({ id: server.id })
      .then((res) => {
        if (!active) return;
        setUri(asString(res.uri || res.wg_conf));
        setSubUrl(asString(res.sub_url));
      })
      .catch((err) => {
        if (!active) return;
        setError(err instanceof Error ? err.message : tr('Ошибка загрузки', 'Load failed'));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [server.id]);

  const qrSrc = uri ? qrSvgDataUri(uri) : '';

  const copyText = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      showToast(tr('Скопировано в буфер обмена', 'Copied to clipboard'), 'success');
    } catch {
      showToast(tr('Не удалось скопировать', 'Failed to copy'), 'error');
    }
  };

  return (
    <div class="ty-stack">
      {loading ? (
        <div class="ty-skeleton" style={{ height: '160px' }} />
      ) : error ? (
        <div class="badge badge-danger">{error}</div>
      ) : (
        <>
          {qrSrc && (
            <div class="tachyon-qr-wrap">
              <img src={qrSrc} alt={`QR ${server.label}`} width={196} height={196} />
            </div>
          )}
          {uri && (
            <div class="ty-stack" style={{ gap: '6px' }}>
              <span class="ty-muted" style={{ fontSize: '12px' }}>
                {tr('Ссылка подключения', 'Connection URI')}
              </span>
              <div class="ty-row">
                <input class="ty-input mono" readOnly value={uri} />
                <button type="button" class="btn" onClick={() => void copyText(uri)}>
                  <IconCopy size={13} />
                  <span>{tr('Копировать', 'Copy')}</span>
                </button>
              </div>
            </div>
          )}
          {subUrl && (
            <div class="ty-row">
              <span class="ty-muted" style={{ fontSize: '12px' }}>
                {tr('Подписка', 'Subscription')}:
              </span>
              <code class="mono">{subUrl}</code>
            </div>
          )}
        </>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal('server-share-qr')}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}
/* @tachyon-full-only:end */

export function openSectionTypesModal(
  currentFilter: DashboardSectionTypeFilter,
  onChange: (next: DashboardSectionTypeFilter) => void,
): void {
  openModal({
    id: 'section-types',
    title: tr('Настройка типов секций на дашборде', 'Dashboard Section Types Filter'),
    size: 'md',
    content: <SectionTypesModal initialFilter={currentFilter} onChange={onChange} />,
  });
}

export function openUrlTestDetailsModal(
  section: DashboardSectionItem,
  onSelectNode: (sectionId: string, tag: string) => Promise<void>,
  onTestLatency: (tag: string) => Promise<number>,
): void {
  openModal({
    id: 'urltest-details',
    title: `${tr('Детали URLTest', 'URLTest details')}: ${section.label}`,
    size: 'lg',
    content: (
      <NodeDetailsModal
        modalId="urltest-details"
        section={section}
        isPriority={false}
        onSelectNode={onSelectNode}
        onTestLatency={onTestLatency}
      />
    ),
  });
}

export function openPriorityDetailsModal(
  section: DashboardSectionItem,
  onSelectNode: (sectionId: string, tag: string) => Promise<void>,
  onTestLatency: (tag: string) => Promise<number>,
): void {
  openModal({
    id: 'priority-details',
    title: `${tr('Детали Priority', 'Priority details')}: ${section.label}`,
    size: 'lg',
    content: (
      <NodeDetailsModal
        modalId="priority-details"
        section={section}
        isPriority={true}
        onSelectNode={onSelectNode}
        onTestLatency={onTestLatency}
      />
    ),
  });
}

export function openAdguardJournalModal(
  stats: AdblockStats,
  period: AdblockPeriod,
  onCleared: () => void,
): void {
  openModal({
    id: 'adguard-journal',
    title: tr('Журнал блокировок рекламы', 'Adblock Log'),
    size: 'lg',
    content: <AdguardJournalModal stats={stats} period={period} onCleared={onCleared} />,
  });
}

/* @tachyon-full-only:start */
export function openServerShareQrModal(server: ServerInboundItem): void {
  openModal({
    id: 'server-share-qr',
    title: `${tr('Подключение / QR', 'Share / QR')}: ${server.label}`,
    size: 'md',
    content: <ServerShareQrModal server={server} />,
  });
}
/* @tachyon-full-only:end */
