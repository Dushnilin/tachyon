import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { tr } from '../../../i18n';
import { draftStore, useDraft } from '../../../store/draftStore';
import { showToast } from '../../../store/toastStore';

export function Ipv6SummaryWidget() {
  useDraft();
  const mode = String(draftStore.getField('settings', 'ipv6_mode') ?? 'auto');
  const leakGuard = draftStore.getField('settings', 'ipv6_leak_guard') !== false;
  const fakeip = draftStore.getField('settings', 'fakeip_enabled') !== false;

  return (
    <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
      <span class="ty-ipv6-badge">IPv6: {mode}</span>
      <span class="ty-ipv6-badge">
        Leak Guard: {leakGuard ? tr('Вкл', 'On') : tr('Выкл', 'Off')}
      </span>
      <span class="ty-fakeip-badge">
        FakeIP: {fakeip ? tr('Вкл', 'On') : tr('Выкл', 'Off')}
      </span>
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

export function RoutingProfilesWidget() {
  const [profiles, setProfiles] = useState<RoutingProfile[]>([]);
  const [activeId, setActiveId] = useState('');
  const [newName, setNewName] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.routingProfiles.list();
      const list = Array.isArray(resp.profiles)
        ? (resp.profiles as RoutingProfile[])
        : [];
      setProfiles(list);
      setActiveId(String(resp.active_profile ?? resp.active ?? ''));
    } catch {
      // Optional subsystem when unconfigured.
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const activate = async (id: string) => {
    setBusy(true);
    try {
      const resp = await endpoints.routingProfiles.activate({ profile: id });
      if (Array.isArray(resp.profiles)) {
        setProfiles(resp.profiles as RoutingProfile[]);
      }
      setActiveId(String(resp.active_profile ?? id));
      showToast(tr('Сценарий активирован', 'Routing profile activated'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка активации', 'Activation failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const saveCurrent = async () => {
    const label = newName.trim();
    if (!label) return;
    setBusy(true);
    try {
      const slug = makeProfileSlug(label);
      const nextProfiles: RoutingProfile[] = [
        ...profiles.map(({ active: _a, label: _l, ...rest }) => ({
          ...rest,
          name: rest.name || _l || rest.id,
        })),
        { id: slug, name: label, enabled: true },
      ];
      const resp = await endpoints.routingProfiles.save({ profiles: nextProfiles });
      setNewName('');
      if (Array.isArray(resp.profiles)) {
        setProfiles(resp.profiles as RoutingProfile[]);
      } else {
        await load();
      }
      showToast(tr('Сценарий сохранён', 'Routing profile saved'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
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
          return (
            <div key={p.id} class="ty-snapshot-row">
              <span style={{ fontSize: '13px', fontWeight: isCurrent ? 600 : 400 }}>
                {p.label || p.name || p.id}
              </span>
              <button
                type="button"
                class={`btn btn-sm ${isCurrent ? 'btn-primary' : ''}`}
                disabled={busy}
                onClick={() => void activate(p.id)}
              >
                {isCurrent ? tr('Активен', 'Active') : tr('Активировать', 'Activate')}
              </button>
            </div>
          );
        })
      )}
    </div>
  );
}

export function KeeneticRciWidget() {
  const [configured, setConfigured] = useState(false);
  const [token, setToken] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.keenetic.rciTokenStatus();
      setConfigured(Boolean(resp.configured || resp.present));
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
      showToast(remove
          ? tr('Токен Keenetic удалён', 'Keenetic token removed')
          : tr('Токен Keenetic сохранён', 'Keenetic token saved'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка RCI токена', 'RCI token error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {configured
            ? tr('Токен настроен (файл 0600)', 'Token configured (0600)')
            : tr('Токен не задан', 'Token not set')}
        </span>
      </div>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="password"
          class="ty-input mono"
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

export function KeeneticPolicySelectWidget() {
  const [policies, setPolicies] = useState<Array<{ id: string; name?: string }>>([]);
  const mode = String(draftStore.getField('settings', 'keenetic_policy_mode') ?? 'off');
  const selectedIds = Array.isArray(draftStore.getField('settings', 'keenetic_policy_ids'))
    ? (draftStore.getField('settings', 'keenetic_policy_ids') as string[])
    : [];

  useEffect(() => {
    endpoints.keenetic
      .policies()
      .then((resp) => {
        const list = Array.isArray(resp.policies)
          ? (resp.policies as Array<{ id: string; name?: string }>)
          : [];
        setPolicies(list);
      })
      .catch(() => undefined);
  }, []);

  const togglePolicy = (id: string) => {
    const next = selectedIds.includes(id)
      ? selectedIds.filter((x) => x !== id)
      : [...selectedIds, id];
    draftStore.setField('settings', 'keenetic_policy_ids', next);
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
        {(['off', 'include', 'exclude'] as const).map((m) => (
          <button
            key={m}
            type="button"
            class={`btn btn-sm ${mode === m ? 'btn-primary' : ''}`}
            onClick={() => draftStore.setField('settings', 'keenetic_policy_mode', m)}
          >
            {m === 'off'
              ? tr('Отключено', 'Off')
              : m === 'include'
                ? tr('Только выбранные', 'Include selected')
                : tr('Кроме выбранных', 'Exclude selected')}
          </button>
        ))}
      </div>
      {policies.length > 0 && mode !== 'off' && (
        <div class="tachyon-stream-tags">
          {policies.map((p) => {
            const active = selectedIds.includes(p.id);
            return (
              <button
                key={p.id}
                type="button"
                class={`btn btn-sm ${active ? 'btn-primary' : ''}`}
                onClick={() => togglePolicy(p.id)}
              >
                {p.name || p.id}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
