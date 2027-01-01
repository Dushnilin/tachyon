import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { Switch } from '../../../components/Switch';
import { tr } from '../../../i18n';
import { useAppSelector } from '../../../store/appStore';
import { draftStore, useDraft } from '../../../store/draftStore';
import { showToast } from '../../../store/toastStore';

const IPV6_MODE_LABELS: Record<string, { ru: string; en: string }> = {
  off: { ru: 'Только IPv4', en: 'IPv4 Only' },
  auto: { ru: 'Авто (IPv4 + IPv6)', en: 'Auto (IPv4 + IPv6)' },
  dual_stack: { ru: 'Двойной стек', en: 'Dual-Stack' },
  tunnel_over_v4: { ru: 'Через IPv4-туннель', en: 'Over IPv4 Tunnel' },
};

function extractIpv6PrefixesFromInterfaces(resp: Record<string, unknown> | null): string[] {
  if (!resp || !Array.isArray(resp.interfaces)) return [];
  const out: string[] = [];
  for (const rawIface of resp.interfaces) {
    if (!rawIface || typeof rawIface !== 'object') continue;
    const iface = rawIface as Record<string, unknown>;
    const v6List = iface['ipv6-address'];
    if (!Array.isArray(v6List)) continue;
    for (const rawAddr of v6List) {
      if (!rawAddr || typeof rawAddr !== 'object') continue;
      const rec = rawAddr as Record<string, unknown>;
      const addr = String(rec.address ?? '').trim();
      const mask = rec.mask !== undefined ? String(rec.mask) : '';
      const lower = addr.toLowerCase();
      if (!addr || lower === '::1' || lower.startsWith('fe80:')) continue;
      const entry = mask ? `${addr}/${mask}` : addr;
      if (!out.includes(entry)) out.push(entry);
    }
  }
  return out;
}

export function Ipv6SummaryWidget() {
  useDraft();
  const bootstrapSys = useAppSelector((s) => s.bootstrap?.system);
  const status = useAppSelector((s) => s.status);
  const [ifacePrefixes, setIfacePrefixes] = useState<string[]>([]);

  useEffect(() => {
    let active = true;
    endpoints.devices
      .networkInterfaces()
      .then((resp) => {
        if (!active) return;
        setIfacePrefixes(extractIpv6PrefixesFromInterfaces(resp));
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const mode = String(draftStore.getField('settings', 'ipv6_mode') ?? 'auto');
  const leakGuard = draftStore.getField('settings', 'ipv6_leak_guard') !== false;
  const fakeip = draftStore.getField('settings', 'fakeip_enabled') !== false;
  const fakeip6Range = String(
    draftStore.getField('settings', 'fakeip_inet6_range') ?? '2001:2::/48',
  );
  const dnsStrategy = String(
    draftStore.getField('settings', 'dns_strategy') ?? 'prefer_ipv4',
  );

  const wan6Raw =
    (status as Record<string, unknown> | null)?.wan6_pd ??
    (bootstrapSys as Record<string, unknown> | undefined)?.wan6_pd ??
    (bootstrapSys as Record<string, unknown> | undefined)?.ipv6_prefix;
  const wan6FromRaw = Array.isArray(wan6Raw)
    ? wan6Raw.map((x) => String(x ?? '').trim()).filter(Boolean).join(', ')
    : typeof wan6Raw === 'string' && wan6Raw.trim()
      ? wan6Raw.trim()
      : '';
  const wan6Text = wan6FromRaw || ifacePrefixes.join(', ');
  const modeLabel = IPV6_MODE_LABELS[mode]
    ? tr(IPV6_MODE_LABELS[mode].ru, IPV6_MODE_LABELS[mode].en)
    : mode;

  const warnings: string[] = [];
  if (dnsStrategy === 'ipv6_only' && mode === 'off') {
    warnings.push(
      tr(
        'Стратегия DNS «Только IPv6» несовместима с режимом «Только IPv4».',
        'DNS strategy "IPv6 Only" conflicts with IPv6 mode "IPv4 Only".',
      ),
    );
  }
  if (mode !== 'off' && !leakGuard) {
    warnings.push(
      tr(
        'Защита от утечек IPv6 выключена: IPv6-трафик может идти напрямую через WAN.',
        'IPv6 Leak Guard is off: IPv6 traffic may bypass tunnels via WAN.',
      ),
    );
  }

  return (
    <div class="ty-stack" style={{ gap: '6px' }} data-ipv6-summary>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <span class="ty-ipv6-badge">IPv6: {modeLabel}</span>
        <span class="ty-ipv6-badge">
          Leak Guard: {leakGuard ? tr('Активна', 'Active') : tr('Выкл', 'Off')}
        </span>
        <span class="ty-fakeip-badge">
          {fakeip
            ? `FakeIP: IPv4 + IPv6 (${fakeip6Range})`
            : `FakeIP: ${tr('Выкл', 'Off')}`}
        </span>
        <span class="ty-ipv6-badge">
          {wan6Text
            ? `WAN6 PD: ${wan6Text}`
            : tr('WAN6 PD: не обнаружен', 'WAN6 PD: not detected')}
        </span>
      </div>
      {warnings.map((msg) => (
        <div key={msg} class="tachyon-ipv6-warning-banner" role="status">
          {msg}
        </div>
      ))}
    </div>
  );
}

interface RoutingProfile {
  id: string;
  name?: string;
  label?: string;
  enabled?: boolean;
  active?: boolean;
  trigger_mode?: string;
  trigger_ifaces?: string[];
  routing_strategy_override?: string;
  default_tunnel_section?: string;
  kick_connections?: string;
  priority?: number;
  probe_baseline_targets?: string[];
  probe_restricted_targets?: string[];
  probe_interval_secs?: number;
  probe_timeout_ms?: number;
  probe_activate_count?: number;
  probe_recover_count?: number;
  probe_check_tunnel?: boolean;
}

function makeProfileSlug(raw: string): string {
  const base = raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '_')
    .replace(/^_+|_+$/g, '');
  return base || `profile_${Date.now()}`;
}

function splitCsvList(raw: string): string[] {
  return raw
    .split(/[\s,;]+/)
    .map((s) => s.trim())
    .filter(Boolean);
}

export function RoutingProfilesWidget() {
  const rawSections = useAppSelector((s) => s.store?.sections);
  const sectionChoices = Array.isArray(rawSections)
    ? (
        rawSections as Array<{
          id?: string;
          label?: string;
          action?: string;
          enabled?: boolean | string;
        }>
      ).filter(
        (s) =>
          s &&
          typeof s.id === 'string' &&
          s.enabled !== false &&
          s.enabled !== '0' &&
          (!s.action || (s.action !== 'hosts' && s.action !== 'dns')),
      )
    : [];

  const [profiles, setProfiles] = useState<RoutingProfile[]>([]);
  const [probeStates, setProbeStates] = useState<Record<string, Record<string, unknown>>>({});
  const [activeId, setActiveId] = useState('');
  const [profileMode, setProfileMode] = useState<'auto' | 'manual'>('auto');
  const [mwan3Info, setMwan3Info] = useState<Record<string, unknown> | null>(null);
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [newName, setNewName] = useState('');
  const [busy, setBusy] = useState(false);

  const applyOverview = useCallback((resp: Record<string, unknown>) => {
    if (Array.isArray(resp.profiles)) {
      setProfiles(resp.profiles as RoutingProfile[]);
    }
    setActiveId(String(resp.active_profile ?? resp.active ?? ''));
    if (resp.mode === 'manual' || resp.mode === 'auto') {
      setProfileMode(resp.mode);
    }
    if (resp.whitelist_probe_states && typeof resp.whitelist_probe_states === 'object') {
      setProbeStates(resp.whitelist_probe_states as Record<string, Record<string, unknown>>);
    }
    if (resp.mwan3 && typeof resp.mwan3 === 'object') {
      setMwan3Info(resp.mwan3 as Record<string, unknown>);
    }
  }, []);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.routingProfiles.list();
      applyOverview(resp);
    } catch {
      // Optional subsystem when unconfigured.
    }
  }, [applyOverview]);

  useEffect(() => {
    void load();
  }, [load]);

  const persistProfiles = async (nextList: RoutingProfile[], msgRu: string, msgEn: string) => {
    setBusy(true);
    try {
      const cleaned = nextList.map(({ active: _a, label: _l, ...rest }) => ({
        ...rest,
        name: rest.name || _l || rest.id,
      }));
      const resp = await endpoints.routingProfiles.save({ profiles: cleaned });
      if (Array.isArray(resp.profiles)) {
        setProfiles(resp.profiles as RoutingProfile[]);
      } else {
        setProfiles(cleaned);
      }
      showToast(tr(msgRu, msgEn), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const activate = async (id: string) => {
    setBusy(true);
    try {
      const resp = await endpoints.routingProfiles.activate({ profile: id });
      applyOverview(resp);
      setActiveId(String(resp.active_profile ?? id));
      if (id === 'auto') setProfileMode('auto');
      showToast(tr('Сценарий активирован', 'Routing profile activated'), 'success');
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка активации', 'Activation failed'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  const toggleMwan3Hook = async (enable: boolean) => {
    setBusy(true);
    try {
      const resp = await endpoints.routingProfiles.mwan3Hook({ enabled: enable });
      applyOverview(resp);
      showToast(
        enable
          ? tr('Хук mwan3 подключён', 'mwan3 hook installed')
          : tr('Хук mwan3 отключён', 'mwan3 hook removed'),
        'success',
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка хука mwan3', 'mwan3 hook error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const saveCurrent = async () => {
    const label = newName.trim();
    if (!label) return;
    const slug = makeProfileSlug(label);
    const nextProfiles: RoutingProfile[] = [
      ...profiles,
      { id: slug, name: label, enabled: true, trigger_mode: 'manual', priority: 10 },
    ];
    setNewName('');
    await persistProfiles(nextProfiles, 'Сценарий сохранён', 'Routing profile saved');
  };

  const addPreset = async (kind: 'wan_backup' | 'whitelist' | 'custom') => {
    const id = `${kind}_${Date.now().toString(36).slice(-4)}`;
    const draft: RoutingProfile =
      kind === 'wan_backup'
        ? {
            id,
            name: tr('Резервный WAN', 'Backup WAN'),
            enabled: true,
            trigger_mode: 'wan_backup',
            trigger_ifaces: ['wanb'],
            routing_strategy_override: 'split',
            kick_connections: 'affected',
            priority: 150,
          }
        : kind === 'whitelist'
          ? {
              id,
              name: tr('Режим белых списков', 'Whitelist Mode'),
              enabled: true,
              trigger_mode: 'manual',
              routing_strategy_override: 'full_tunnel',
              kick_connections: 'all',
              priority: 200,
              probe_baseline_targets: ['77.88.8.8:443', 'vk.com:443', 'yandex.ru:443'],
              probe_restricted_targets: ['1.1.1.1:443', '8.8.8.8:443', '9.9.9.9:443'],
              probe_interval_secs: 30,
              probe_timeout_ms: 3000,
              probe_activate_count: 3,
              probe_recover_count: 3,
              probe_check_tunnel: true,
            }
          : {
              id,
              name: tr('Новый сценарий', 'Custom Scenario'),
              enabled: true,
              trigger_mode: 'manual',
              kick_connections: 'none',
              priority: 100,
            };
    setExpandedId(id);
    await persistProfiles([...profiles, draft], 'Сценарий добавлен', 'Scenario added');
  };

  const patchProfile = (id: string, patch: Partial<RoutingProfile>) => {
    setProfiles((prev) =>
      prev.map((p) => (p.id === id ? { ...p, ...patch } : p)),
    );
  };

  const deleteProfile = async (id: string) => {
    const next = profiles.filter((p) => p.id !== id);
    if (expandedId === id) setExpandedId(null);
    await persistProfiles(next, 'Сценарий удалён', 'Scenario removed');
  };

  const activeProfileObj = profiles.find((p) => p.active || (activeId && p.id === activeId));
  const mwan3Installed = Boolean(mwan3Info?.installed);
  const mwan3HookInstalled = Boolean(mwan3Info?.hook_installed);

  return (
    <div class="tachyon-settings-list-card" data-routing-profiles-widget>
      {(activeId || activeProfileObj || mwan3Installed) && (
        <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
          <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
            <span class="ty-muted" style={{ fontSize: '12px' }}>
              {tr('Активный сценарий:', 'Active profile:')}{' '}
              <strong style={{ color: 'var(--text)' }}>
                {activeProfileObj?.label || activeProfileObj?.name || activeId || tr('Базовый', 'Default')}
              </strong>
            </span>
            <span class={`badge ${profileMode === 'manual' ? 'badge-warn' : 'badge-ok'}`}>
              {profileMode === 'manual' ? tr('Вручную', 'Manual') : tr('Авто', 'Auto')}
            </span>
            {profileMode === 'manual' && (
              <button
                type="button"
                class="btn btn-sm"
                disabled={busy}
                onClick={() => void activate('auto')}
              >
                {tr('Вернуть в Авто', 'Return to Auto')}
              </button>
            )}
          </div>
          {mwan3Installed && (
            <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
              <span class={`badge ${mwan3HookInstalled ? 'badge-ok' : 'badge-off'}`}>
                mwan3: {mwan3Info?.running ? tr('активен', 'running') : tr('установлен', 'installed')}
              </span>
              <button
                type="button"
                class="btn btn-sm"
                disabled={busy}
                onClick={() => void toggleMwan3Hook(!mwan3HookInstalled)}
              >
                {mwan3HookInstalled
                  ? tr('Отключить хук mwan3', 'Remove mwan3 hook')
                  : tr('Подключить хук mwan3', 'Install mwan3 hook')}
              </button>
            </div>
          )}
        </div>
      )}

      <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void addPreset('wan_backup')}>
          {tr('+ Резервный WAN', '+ Backup WAN')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void addPreset('whitelist')}>
          {tr('+ Белые списки', '+ Whitelist Mode')}
        </button>
        <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void addPreset('custom')}>
          {tr('+ Свой сценарий', '+ Custom Scenario')}
        </button>
      </div>

      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 220px', width: 'auto' }}
          value={newName}
          placeholder={tr('Название нового сценария…', 'New profile name…')}
          onInput={(e) => setNewName((e.currentTarget as HTMLInputElement).value)}
        />
        <button
          type="button"
          class="btn btn-sm"
          disabled={busy || !newName.trim()}
          onClick={() => void saveCurrent()}
        >
          {tr('Сохранить текущий', 'Save current')}
        </button>
      </div>

      {profiles.length === 0 ? (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Сценарии маршрутизации ещё не созданы.', 'No routing profiles saved yet.')}
        </span>
      ) : (
        profiles.map((p) => {
          const isCurrent = p.active || (activeId && activeId === p.id);
          const isExpanded = expandedId === p.id;
          const probeState = probeStates[p.id];
          return (
            <div key={p.id} class="tachyon-ui-quick-card" data-routing-profile-id={p.id}>
              <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
                <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
                  <span style={{ fontSize: '13px', fontWeight: isCurrent ? 600 : 500 }}>
                    {p.label || p.name || p.id}
                  </span>
                  {p.trigger_mode && (
                    <span class="tachyon-stream-tag">{p.trigger_mode}</span>
                  )}
                  {probeState?.status && (
                    <span class="tachyon-stream-tag">
                      probe: {String(probeState.status)}
                    </span>
                  )}
                </div>
                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  <button
                    type="button"
                    class={`btn btn-sm ${isCurrent ? 'btn-primary' : ''}`}
                    disabled={busy}
                    onClick={() => void activate(p.id)}
                  >
                    {isCurrent ? tr('Активен', 'Active') : tr('Активировать', 'Activate')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm"
                    onClick={() => setExpandedId(isExpanded ? null : p.id)}
                  >
                    {isExpanded ? tr('Свернуть', 'Collapse') : tr('Настроить', 'Edit')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-sm btn-danger"
                    disabled={busy}
                    onClick={() => void deleteProfile(p.id)}
                  >
                    {tr('Удалить', 'Delete')}
                  </button>
                </div>
              </div>

              {isExpanded && (
                <div class="ty-stack" style={{ gap: '8px', paddingTop: '6px' }}>
                  <div class="tachyon-stream-settings-grid">
                    <label class="tachyon-auth-field">
                      <span class="tachyon-auth-label">{tr('Имя сценария', 'Profile name')}</span>
                      <input
                        type="text"
                        class="ty-input"
                        aria-label={tr('Имя сценария', 'Profile name')}
                        value={p.name ?? p.label ?? ''}
                        onInput={(e) =>
                          patchProfile(p.id, { name: (e.currentTarget as HTMLInputElement).value })
                        }
                      />
                    </label>
                    <label class="tachyon-auth-field">
                      <span class="tachyon-auth-label">{tr('Триггер активации', 'Trigger mode')}</span>
                      <select
                        class="ty-select"
                        aria-label={tr('Триггер активации', 'Trigger mode')}
                        value={p.trigger_mode ?? 'manual'}
                        onChange={(e) =>
                          patchProfile(p.id, {
                            trigger_mode: (e.currentTarget as HTMLSelectElement).value,
                          })
                        }
                      >
                        <option value="manual">{tr('Вручную', 'Manual')}</option>
                        <option value="wan_backup">{tr('Резервный WAN', 'Backup WAN')}</option>
                        <option value="wan_primary">{tr('Основной WAN', 'Primary WAN')}</option>
                        <option value="wan_iface">{tr('Интерфейс WAN (mwan3)', 'WAN interface (mwan3)')}</option>
                        <option value="whitelist_probe">{tr('Проверка белых списков', 'Whitelist probe')}</option>
                      </select>
                    </label>
                    {p.trigger_mode === 'wan_iface' && (
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Интерфейсы триггера', 'Trigger interfaces')}</span>
                        <input
                          type="text"
                          class="ty-input"
                          aria-label={tr('Интерфейсы триггера', 'Trigger interfaces')}
                          placeholder="wanb, wg0"
                          value={(p.trigger_ifaces ?? []).join(', ')}
                          onInput={(e) =>
                            patchProfile(p.id, {
                              trigger_ifaces: splitCsvList((e.currentTarget as HTMLInputElement).value),
                            })
                          }
                        />
                      </label>
                    )}
                    <label class="tachyon-auth-field">
                      <span class="tachyon-auth-label">{tr('Переопределение стратегии', 'Strategy override')}</span>
                      <select
                        class="ty-select"
                        aria-label={tr('Переопределение стратегии', 'Strategy override')}
                        value={p.routing_strategy_override ?? ''}
                        onChange={(e) =>
                          patchProfile(p.id, {
                            routing_strategy_override: (e.currentTarget as HTMLSelectElement).value,
                          })
                        }
                      >
                        <option value="">{tr('По умолчанию', 'Default')}</option>
                        <option value="split">{tr('Выборочно (split)', 'Split routing')}</option>
                        <option value="full_tunnel">{tr('Всё в туннель', 'Full tunnel')}</option>
                      </select>
                    </label>
                    {p.routing_strategy_override === 'full_tunnel' && (
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Секция туннеля', 'Default tunnel section')}</span>
                        <select
                          class="ty-select"
                          aria-label={tr('Секция туннеля', 'Default tunnel section')}
                          value={p.default_tunnel_section ?? ''}
                          onChange={(e) =>
                            patchProfile(p.id, {
                              default_tunnel_section: (e.currentTarget as HTMLSelectElement).value,
                            })
                          }
                        >
                          <option value="">{tr('— Без переопределения —', '— Unchanged —')}</option>
                          {sectionChoices.map((s) => (
                            <option key={s.id} value={String(s.id)}>
                              {s.label || s.id}
                            </option>
                          ))}
                        </select>
                      </label>
                    )}
                    <label class="tachyon-auth-field">
                      <span class="tachyon-auth-label">{tr('Сброс сессий', 'Kick connections')}</span>
                      <select
                        class="ty-select"
                        aria-label={tr('Сброс сессий', 'Kick connections')}
                        value={p.kick_connections ?? 'none'}
                        onChange={(e) =>
                          patchProfile(p.id, {
                            kick_connections: (e.currentTarget as HTMLSelectElement).value,
                          })
                        }
                      >
                        <option value="none">{tr('Не сбрасывать', 'None')}</option>
                        <option value="affected">{tr('Затронутые сессии', 'Affected only')}</option>
                        <option value="all">{tr('Все сессии', 'All connections')}</option>
                      </select>
                    </label>
                    <label class="tachyon-auth-field">
                      <span class="tachyon-auth-label">{tr('Приоритет', 'Priority')}</span>
                      <input
                        type="number"
                        class="ty-input ty-tabnum"
                        aria-label={tr('Приоритет', 'Priority')}
                        value={String(p.priority ?? 10)}
                        onInput={(e) =>
                          patchProfile(p.id, {
                            priority: Number((e.currentTarget as HTMLInputElement).value) || 0,
                          })
                        }
                      />
                    </label>
                  </div>

                  {p.trigger_mode === 'whitelist_probe' && (
                    <div class="tachyon-stream-settings-grid" data-whitelist-probe-grid>
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Базовые цели проверки', 'Baseline probe targets')}</span>
                        <input
                          type="text"
                          class="ty-input mono"
                          aria-label={tr('Базовые цели проверки', 'Baseline probe targets')}
                          placeholder="77.88.8.8:443, vk.com:443"
                          value={(p.probe_baseline_targets ?? []).join(', ')}
                          onInput={(e) =>
                            patchProfile(p.id, {
                              probe_baseline_targets: splitCsvList((e.currentTarget as HTMLInputElement).value),
                            })
                          }
                        />
                      </label>
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Цели ограниченного доступа', 'Restricted probe targets')}</span>
                        <input
                          type="text"
                          class="ty-input mono"
                          aria-label={tr('Цели ограниченного доступа', 'Restricted probe targets')}
                          placeholder="1.1.1.1:443, 8.8.8.8:443"
                          value={(p.probe_restricted_targets ?? []).join(', ')}
                          onInput={(e) =>
                            patchProfile(p.id, {
                              probe_restricted_targets: splitCsvList((e.currentTarget as HTMLInputElement).value),
                            })
                          }
                        />
                      </label>
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Интервал (сек)', 'Interval (s)')}</span>
                        <input
                          type="number"
                          class="ty-input ty-tabnum"
                          aria-label={tr('Интервал (сек)', 'Interval (s)')}
                          value={String(p.probe_interval_secs ?? 30)}
                          onInput={(e) =>
                            patchProfile(p.id, {
                              probe_interval_secs: Number((e.currentTarget as HTMLInputElement).value) || 30,
                            })
                          }
                        />
                      </label>
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Таймаут (мс)', 'Timeout (ms)')}</span>
                        <input
                          type="number"
                          class="ty-input ty-tabnum"
                          aria-label={tr('Таймаут (мс)', 'Timeout (ms)')}
                          value={String(p.probe_timeout_ms ?? 3000)}
                          onInput={(e) =>
                            patchProfile(p.id, {
                              probe_timeout_ms: Number((e.currentTarget as HTMLInputElement).value) || 3000,
                            })
                          }
                        />
                      </label>
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Порог активации (сбоев)', 'Activate threshold (failures)')}</span>
                        <input
                          type="number"
                          min={1}
                          class="ty-input ty-tabnum"
                          aria-label={tr('Порог активации (сбоев)', 'Activate threshold (failures)')}
                          placeholder="3"
                          value={String(p.probe_activate_count ?? 3)}
                          onInput={(e) =>
                            patchProfile(p.id, {
                              probe_activate_count: Math.max(
                                1,
                                Number((e.currentTarget as HTMLInputElement).value) || 3,
                              ),
                            })
                          }
                        />
                      </label>
                      <label class="tachyon-auth-field">
                        <span class="tachyon-auth-label">{tr('Порог восстановления (успехов)', 'Recover threshold (successes)')}</span>
                        <input
                          type="number"
                          min={1}
                          class="ty-input ty-tabnum"
                          aria-label={tr('Порог восстановления (успехов)', 'Recover threshold (successes)')}
                          placeholder="3"
                          value={String(p.probe_recover_count ?? 3)}
                          onInput={(e) =>
                            patchProfile(p.id, {
                              probe_recover_count: Math.max(
                                1,
                                Number((e.currentTarget as HTMLInputElement).value) || 3,
                              ),
                            })
                          }
                        />
                      </label>
                      <label class="ty-row" style={{ gap: '8px', fontSize: '12px' }}>
                        <Switch
                          checked={p.probe_check_tunnel !== false}
                          onChange={(checked) =>
                            patchProfile(p.id, { probe_check_tunnel: checked })
                          }
                        />
                        {tr('Проверять туннель', 'Check tunnel')}
                      </label>
                    </div>
                  )}

                  <div class="ty-row" style={{ gap: '8px' }}>
                    <button
                      type="button"
                      class="btn btn-sm btn-primary"
                      disabled={busy}
                      onClick={() =>
                        void persistProfiles(
                          profiles,
                          'Сценарии сохранены',
                          'Scenarios saved',
                        )
                      }
                    >
                      {tr('Сохранить сценарии', 'Save scenarios')}
                    </button>
                  </div>
                </div>
              )}
            </div>
          );
        })
      )}
    </div>
  );
}

export function KeeneticRciWidget() {
  const [configured, setConfigured] = useState(false);
  const [valid, setValid] = useState<boolean | null>(null);
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.keenetic.rciTokenStatus();
      setConfigured(Boolean(resp.has_token ?? resp.configured ?? resp.present));
      setValid(typeof resp.valid === 'boolean' ? resp.valid : null);
    } catch {
      // Non-Keenetic devices return empty/unsupported status.
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const save = async (remove = false) => {
    setBusy(true);
    try {
      await endpoints.keenetic.saveRciToken(remove ? { remove: true } : { token });
      setToken('');
      await load();
      showToast(
        remove
          ? tr('Токен Keenetic удалён', 'Keenetic token removed')
          : tr('Токен Keenetic сохранён', 'Keenetic token saved'),
        'success',
      );
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : tr('Ошибка RCI токена', 'RCI token error'),
        'error',
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {!configured
            ? tr('Токен не задан', 'Token not set')
            : valid === false
              ? tr('Токен задан, но недействителен', 'Token set but invalid')
              : valid === true
                ? tr('Токен настроен и проверен (0600)', 'Token set and valid (0600)')
                : tr('Токен настроен (файл 0600)', 'Token configured (0600)')}
        </span>
      </div>
      <div class="ty-hint">
        {tr(
          'Создайте токен в веб-интерфейсе Keenetic: Пользователи → Токены доступа → Добавить токен.',
          'Create a token in Keenetic web UI: Users → Access tokens → Add token.',
        )}
      </div>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="password"
          class="ty-input mono"
          autoComplete="new-password"
          data-lpignore="true"
          value={token}
          placeholder={tr('Введите новый RCI-токен', 'Enter new RCI token')}
          onInput={(e) => setToken((e.currentTarget as HTMLInputElement).value)}
        />
        <button
          type="button"
          class="btn btn-sm btn-primary"
          disabled={busy || !token.trim()}
          onClick={() => void save(false)}
        >
          {tr('Сохранить', 'Save')}
        </button>
        {configured && (
          <button
            type="button"
            class="btn btn-sm btn-danger"
            disabled={busy}
            onClick={() => void save(true)}
          >
            {tr('Удалить', 'Remove')}
          </button>
        )}
      </div>
    </div>
  );
}

interface KeeneticPolicyItem {
  id: string;
  name?: string;
  description?: string;
  mark?: number | string;
}

export function KeeneticPolicySelectWidget() {
  useDraft();
  const [policies, setPolicies] = useState<KeeneticPolicyItem[]>([]);
  const [policyStatus, setPolicyStatus] = useState<string>('ok');
  const [stale, setStale] = useState(false);
  const [applyFailed, setApplyFailed] = useState(false);
  const [removedIds, setRemovedIds] = useState<string[]>([]);
  const [loading, setLoading] = useState(false);
  const rawMode = String(draftStore.getField('settings', 'keenetic_policy_mode') ?? 'all');
  const mode = rawMode === 'selected' ? 'selected' : 'all';
  const selectedIds = Array.isArray(draftStore.getField('settings', 'keenetic_policy_ids'))
    ? (draftStore.getField('settings', 'keenetic_policy_ids') as string[])
    : [];

  const loadPolicies = useCallback(async () => {
    setLoading(true);
    try {
      const resp = await endpoints.keenetic.policies();
      setPolicies(
        Array.isArray(resp.policies) ? (resp.policies as KeeneticPolicyItem[]) : [],
      );
      const rawStatus =
        typeof resp.status === 'string' && resp.status.trim()
          ? resp.status.trim()
          : typeof resp.error === 'string' && resp.error.trim()
            ? resp.error.trim()
            : resp.ok === false
              ? 'error'
              : 'ok';
      setPolicyStatus(rawStatus);
      setStale(Boolean(resp.stale ?? (resp.cached && rawStatus !== 'ok')));
      setApplyFailed(Boolean(resp.apply_failed));
      setRemovedIds(
        Array.isArray(resp.removed) ? resp.removed.map((x) => String(x)) : [],
      );
    } catch {
      setPolicies([]);
      setPolicyStatus('error');
      setStale(false);
      setApplyFailed(false);
      setRemovedIds([]);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadPolicies();
  }, [loadPolicies]);

  const togglePolicy = (id: string) => {
    const next = selectedIds.includes(id)
      ? selectedIds.filter((x) => x !== id)
      : [...selectedIds, id];
    draftStore.setField('settings', 'keenetic_policy_ids', next);
  };

  const ready = policyStatus === 'ok';
  const policyIdsSet = new Set(policies.map((p) => p.id));
  const blockedIds = new Set(removedIds);
  for (const id of selectedIds) {
    if (ready && !policyIdsSet.has(id)) {
      blockedIds.add(id);
    }
  }

  const messages: string[] = [];
  if (!ready) {
    const errorMap: Record<string, string> = {
      token_required: tr('Keenetic требует авторизацию.', 'Keenetic requires authentication.'),
      access_denied: tr(
        'Keenetic отклонил запрос. Проверьте права токена.',
        'Keenetic rejected the request. Check token permissions.',
      ),
      invalid_token_file: tr(
        'Не удалось прочитать файл токена.',
        'Cannot read the token file.',
      ),
      invalid_response: tr(
        'Keenetic вернул некорректный ответ.',
        'Invalid response from Keenetic.',
      ),
      state_error: tr(
        'Не удалось прочитать или сохранить список удалённых политик. Проверьте хранилище Tachyon.',
        'Cannot read or save removed policies. Check Tachyon storage.',
      ),
    };
    messages.push(
      errorMap[policyStatus] ??
        tr(
          'Список недоступен. Проверьте RCI и обновите список.',
          'Unable to read policies. Check RCI and refresh.',
        ),
    );
    if (['token_required', 'access_denied', 'invalid_token_file'].includes(policyStatus)) {
      messages.push(
        tr(
          'На роутере по SSH выполните tachyon keenetic-token, затем обновите список.',
          'Run tachyon keenetic-token over SSH on the router, then refresh.',
        ),
      );
    }
    if (stale) {
      messages.push(
        tr(
          'Предыдущий список доступен только для чтения.',
          'Showing the previous list in read-only mode.',
        ),
      );
    }
  }
  if (applyFailed) {
    messages.push(
      tr(
        'Проверьте правила перехвата. Последнее применение завершилось ошибкой.',
        'Last apply failed. Check interception rules.',
      ),
    );
  }
  if (ready && blockedIds.size > 0) {
    messages.push(
      tr(
        'Политика исчезла. Сначала сохраните настройки без неё. Затем её можно выбрать заново.',
        'A policy disappeared. Save without it before selecting it again.',
      ),
    );
  }

  return (
    <div class="tachyon-settings-list-card" data-keenetic-policy-widget>
      <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap', justifyContent: 'space-between' }}>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          <button
            type="button"
            class={`btn btn-sm ${mode === 'all' ? 'btn-primary' : ''}`}
            onClick={() => draftStore.setField('settings', 'keenetic_policy_mode', 'all')}
          >
            {tr('Все политики', 'All policies')}
          </button>
          <button
            type="button"
            class={`btn btn-sm ${mode === 'selected' ? 'btn-primary' : ''}`}
            onClick={() => draftStore.setField('settings', 'keenetic_policy_mode', 'selected')}
          >
            {tr('Только выбранные', 'Selected policies only')}
          </button>
        </div>
        <button
          type="button"
          class="btn btn-sm"
          disabled={loading}
          onClick={() => void loadPolicies()}
        >
          {loading ? tr('Обновление…', 'Refreshing…') : tr('Обновить', 'Refresh')}
        </button>
      </div>

      {messages.length > 0 && (
        <div class="tachyon-ipv6-warning-banner" role="status" data-keenetic-policy-warnings>
          {messages.join(' ')}
        </div>
      )}

      {mode === 'selected' && (
        <>
          <div class="ty-muted" style={{ fontSize: '11.5px' }}>
            {tr(
              'Глобальные ручные исключения сохраняют приоритет над выбранными политиками.',
              'Manual global exclusions remain in effect alongside selected policies.',
            )}
          </div>
          {policies.length === 0 && blockedIds.size === 0 ? (
            <span class="ty-muted" style={{ fontSize: '12px' }}>
              {tr('Политики Keenetic не обнаружены.', 'No Keenetic policies returned.')}
            </span>
          ) : (
            <div class="tachyon-stream-tags">
              {policies.map((p) => {
                const active = selectedIds.includes(p.id);
                const markNum = typeof p.mark === 'number' ? p.mark : Number(p.mark ?? 0);
                const hasMark = Number.isFinite(markNum) && markNum > 0;
                const markLabel = hasMark ? `0x${markNum.toString(16)}` : tr('нет метки', 'no mark');
                const label = p.description?.trim() || p.name?.trim() || p.id;
                const tip = !hasMark
                  ? tr(
                      `${p.id}: нет активной метки NDM. Назначьте активное подключение в Keenetic (Приоритеты подключений).`,
                      `${p.id}: no active NDM mark. Assign an active connection in Keenetic Connection Priorities.`,
                    )
                  : p.id;
                return (
                  <button
                    key={p.id}
                    type="button"
                    title={tip}
                    disabled={!ready || (!hasMark && !active)}
                    class={`btn btn-sm ${active ? 'btn-primary' : ''}`}
                    onClick={() => togglePolicy(p.id)}
                  >
                    {label} ({markLabel})
                  </button>
                );
              })}
              {Array.from(blockedIds)
                .filter((id) => !policyIdsSet.has(id) && selectedIds.includes(id))
                .map((id) => (
                  <button
                    key={id}
                    type="button"
                    class="btn btn-sm btn-danger"
                    onClick={() => togglePolicy(id)}
                  >
                    {id} ({tr('исчезла', 'disappeared')})
                  </button>
                ))}
            </div>
          )}
        </>
      )}
    </div>
  );
}
