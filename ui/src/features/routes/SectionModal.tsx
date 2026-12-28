import { useMemo, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { DynamicList } from '../../components/DynamicList';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { ClientHelloPreview } from './ClientHelloPreview';
import {
  FAKE_SNI_SUGGESTIONS,
  entityId,
  entityLabel,
  getDesyncFoolingOptions,
  getDesyncModes,
  getDesyncPresets,
  makeId,
  parseLineList,
  parseStringList,
  sectionActionValue,
} from './types';

export interface SectionModalProps {
  initial?: JsonRecord | null;
  initialTab?: SectionTab;
  allSections: JsonRecord[];
  conditions: JsonRecord[];
  sources: JsonRecord[];
  balancers: JsonRecord[];
  groups: JsonRecord[];
  onClose: () => void;
  onSaved: () => void;
}

type SectionTab = 'settings' | 'conditions' | 'servers' | 'manual';

export function SectionModal({
  initial,
  initialTab,
  allSections,
  conditions,
  sources,
  balancers,
  groups,
  onClose,
  onSaved,
}: SectionModalProps) {
  const isNew = !initial || !entityId(initial);
  const [tab, setTab] = useState<SectionTab>(initialTab ?? 'settings');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const [draft, setDraft] = useState<JsonRecord>(() => {
    const base: JsonRecord = initial ? { ...initial } : {};
    const id = entityId(base) || makeId('sec');
    const action = sectionActionValue(base);
    return {
      ...base,
      id,
      enabled: base.enabled === undefined ? true : asBool(base.enabled, true),
      hidden: asBool(base.hidden, false),
      label: asString(base.label || base.name, ''),
      description: asString(base.description, ''),
      icon_domain: asString(base.icon_domain, ''),
      prefix_text: asString(base.prefix_text, ''),
      connection_type: action,
      action,
      condition_refs: parseStringList(base.condition_refs),
      condition_operator: asString(base.condition_operator, 'or'),
      condition_expression: asString(base.condition_expression, ''),
      outbound_source_refs: parseStringList(base.outbound_source_refs),
      group_members: parseStringList(base.group_members),
      balancer_refs: parseStringList(base.balancer_refs),
      outbound_group_refs: parseStringList(base.outbound_group_refs),
      outbound_group_levels: parseStringList(base.outbound_group_levels),
      section_selection_mode: asString(base.section_selection_mode, 'selector'),
      selector_auto_failover: asBool(base.selector_auto_failover, false),
      section_health_url: asString(base.section_health_url, ''),
      fail_policy: asString(base.fail_policy, ''),
      outbound_detour_enabled: asBool(base.outbound_detour_enabled, false),
      outbound_detour_section: asString(base.outbound_detour_section, ''),
      mixed_proxy_enabled: asBool(base.mixed_proxy_enabled, false),
      mixed_proxy_port: asNumber(base.mixed_proxy_port, 0),
      routed_dns_enabled: asBool(base.routed_dns_enabled, false),
      routed_dns_use_global: asBool(base.routed_dns_use_global, false),
      routed_dns_servers: parseStringList(base.routed_dns_servers),
      dns_servers: parseStringList(base.dns_servers),
      dns_use_wan: asBool(base.dns_use_wan, false),
      domains: parseStringList(base.domains),
      ports: parseStringList(base.ports),
      disable_fakeip: asBool(base.disable_fakeip, false),
      ipv6_support: asString(base.ipv6_support, ''),
      bind_interface: asString(base.bind_interface, ''),
      desync_preset: asString(base.desync_preset, 'auto'),
      desync_mode: asString(base.desync_mode, 'fake_split'),
      desync_fooling: asString(base.desync_fooling, ''),
      desync_auto_tune:
        base.desync_auto_tune === undefined ? true : asBool(base.desync_auto_tune, true),
      desync_split_pos: asString(base.desync_split_pos, 'midsld'),
      desync_fake_ttl: asNumber(base.desync_fake_ttl, 0),
      desync_fake_sni: asString(base.desync_fake_sni, ''),
      desync_repeats: asNumber(base.desync_repeats, 0),
      desync_split_delay_ms: asNumber(base.desync_split_delay_ms, 0),
      desync_tlsrec_first: asBool(base.desync_tlsrec_first, false),
      desync_seqovl: asNumber(base.desync_seqovl, 0),
      desync_syndata: asBool(base.desync_syndata, false),
      desync_wsize: asNumber(base.desync_wsize, 0),
      desync_ipfrag: asBool(base.desync_ipfrag, false),
      desync_udp_fake:
        base.desync_udp_fake === undefined ? true : asBool(base.desync_udp_fake, true),
      desync_udp_repeats: asNumber(base.desync_udp_repeats, 0),
      desync_udp_fake_ttl: asNumber(base.desync_udp_fake_ttl, 0),
      desync_udplen: asNumber(base.desync_udplen, 0),
      nfqws2_opt: asString(base.nfqws2_opt, ''),
      nfqws_opt: asString(base.nfqws_opt, ''),
      byedpi_cmd_opts: asString(base.byedpi_cmd_opts, ''),
      fptn_access_token: asString(base.fptn_access_token, ''),
      fptn_sni: asString(base.fptn_sni, ''),
      dns_hosts: asString(base.dns_hosts, ''),
      hosts_list_urls: parseStringList(base.hosts_list_urls),
    };
  });

  const patch = (partial: JsonRecord) => setDraft((prev) => ({ ...prev, ...partial }));

  const action = sectionActionValue(draft);
  const isDesync = action === 'desync';
  const desyncPreset = asString(draft.desync_preset, 'auto');

  const conditionChoices = useMemo(
    () =>
      conditions.map((c) => ({
        value: entityId(c),
        label: entityLabel(c),
        badge: asString(c.condition_type, 'atomic'),
      })),
    [conditions],
  );

  const sourceChoices = useMemo(
    () =>
      sources.map((s) => ({
        value: entityId(s),
        label: entityLabel(s),
        badge: asString(s.source_type, 'subscription'),
      })),
    [sources],
  );

  const balancerChoices = useMemo(
    () =>
      balancers.map((b) => ({
        value: entityId(b),
        label: entityLabel(b),
        badge: asString(b.balancer_type, 'urltest'),
      })),
    [balancers],
  );

  const groupChoices = useMemo(
    () =>
      groups.map((g) => ({
        value: entityId(g),
        label: entityLabel(g),
      })),
    [groups],
  );

  const otherSections = useMemo(
    () => allSections.filter((s) => entityId(s) !== entityId(draft)),
    [allSections, draft],
  );

  const handleSave = async () => {
    const label = asString(draft.label).trim();
    if (!label) {
      setError(tr('Укажите название секции.', 'Section name is required.'));
      setTab('settings');
      return;
    }
    setSaving(true);
    setError('');
    try {
      const payload: JsonRecord = {
        ...draft,
        label,
        connection_type: action,
        action,
        mixed_proxy_port: Number(draft.mixed_proxy_port) || 0,
        desync_fake_ttl: Number(draft.desync_fake_ttl) || 0,
        desync_repeats: Number(draft.desync_repeats) || 0,
        desync_split_delay_ms: Number(draft.desync_split_delay_ms) || 0,
        desync_seqovl: Number(draft.desync_seqovl) || 0,
        desync_wsize: Number(draft.desync_wsize) || 0,
        desync_udp_repeats: Number(draft.desync_udp_repeats) || 0,
        desync_udp_fake_ttl: Number(draft.desync_udp_fake_ttl) || 0,
        desync_udplen: Number(draft.desync_udplen) || 0,
      };
      const resp = await endpoints.sections.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Не удалось сохранить секцию', 'Failed to save section')));
        return;
      }
      showToast(
        isNew
          ? tr('Секция создана', 'Section created')
          : tr('Секция сохранена', 'Section saved'),
        'success',
      );
      onSaved();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const tabs: Array<{ id: SectionTab; label: string }> = [
    { id: 'settings', label: tr('Настройки', 'Settings') },
    { id: 'conditions', label: tr('Условия', 'Conditions') },
    { id: 'servers', label: tr('Серверы', 'Servers') },
    { id: 'manual', label: tr('Ручная настройка', 'Manual setup') },
  ];

  return (
    <div class="ty-stack">
      <div class="ty-tabs" role="tablist">
        {tabs.map((item) => (
          <button
            key={item.id}
            type="button"
            role="tab"
            aria-selected={tab === item.id}
            class={`ty-tab${tab === item.id ? ' is-active' : ''}`}
            onClick={() => setTab(item.id)}
          >
            {item.label}
          </button>
        ))}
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
            fontSize: '12.5px',
          }}
        >
          {error}
        </div>
      )}

      {tab === 'settings' && (
        <div class="ty-stack">
          <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap' }}>
            <Switch
              checked={asBool(draft.enabled, true)}
              label={tr('Включена', 'Enabled')}
              onChange={(next) => patch({ enabled: next })}
            />
            <Switch
              checked={asBool(draft.hidden, false)}
              label={tr('Скрыть на дашборде', 'Hide on dashboard')}
              onChange={(next) => patch({ hidden: next })}
            />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Название секции', 'Section name')}</span>
              <input
                type="text"
                class="ty-input"
                data-field="label"
                value={asString(draft.label)}
                placeholder={tr('Например: Видео и стриминг', 'e.g. Streaming')}
                onInput={(e) => patch({ label: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Действие / тип', 'Action / Type')}</span>
              <Select
                value={action}
                onChange={(val) => patch({ connection_type: val, action: val })}
                options={[
                  { value: 'proxy', label: tr('Прокси / Туннель', 'Proxy / Tunnel') },
                  { value: 'desync', label: tr('Desync (фрагментация пакетов)', 'Desync (packet fragmentation)') },
                  { value: 'direct', label: tr('Напрямую (Direct)', 'Direct') },
                  { value: 'block', label: tr('Блокировать (Block)', 'Block') },
                  { value: 'dns', label: tr('Только DNS', 'DNS only') },
                  { value: 'hosts', label: 'Hosts' },
                  { value: 'awg', label: 'AmneziaWG' },
                  { value: 'warp', label: 'Cloudflare WARP' },
                  { value: 'fptn', label: 'FPTN' },
                  { value: 'tailscale', label: 'Tailscale' },
                  { value: 'group', label: tr('Группа секций (group)', 'Section group') },
                ]}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Домен иконки', 'Icon domain')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.icon_domain)}
                placeholder="youtube.com"
                onInput={(e) => patch({ icon_domain: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Префикс бейджа', 'Badge prefix')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.prefix_text)}
                placeholder="RU / EU"
                onInput={(e) => patch({ prefix_text: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>

          {action === 'dns' && (
            <div class="ty-stack" style={{ gap: '6px' }}>
              <Switch
                checked={asBool(draft.dns_use_wan, false)}
                label={tr('DNS провайдера (WAN)', 'ISP DNS (WAN)')}
                onChange={(next) => patch({ dns_use_wan: next })}
              />
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('DNS-серверы секции (dns_servers)', 'Section DNS servers (dns_servers)')}
              </span>
              <DynamicList
                values={parseStringList(draft.dns_servers)}
                placeholder="1.1.1.1 / https://dns.google/dns-query"
                onChange={(next) => patch({ dns_servers: next })}
              />
            </div>
          )}

          {action === 'fptn' && (
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>
                  {tr('Токен доступа FPTN (fptn_access_token)', 'FPTN access token')}
                </span>
                <input
                  type="text"
                  class="ty-input"
                  data-field="fptn_access_token"
                  value={asString(draft.fptn_access_token)}
                  placeholder="fptn://..."
                  onInput={(e) => patch({ fptn_access_token: (e.currentTarget as HTMLInputElement).value })}
                />
              </label>
              <label class="ty-stack" style={{ gap: '4px' }}>
                <span style={{ fontSize: '12px', fontWeight: 500 }}>FPTN SNI</span>
                <input
                  type="text"
                  class="ty-input"
                  data-field="fptn_sni"
                  value={asString(draft.fptn_sni)}
                  onInput={(e) => patch({ fptn_sni: (e.currentTarget as HTMLInputElement).value })}
                />
              </label>
            </div>
          )}

          {action === 'group' && (
            <div class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Участники группы (group_members)', 'Group members (group_members)')}
              </span>
              <SearchableMultiSelect
                values={parseStringList(draft.group_members)}
                choices={[
                  ...otherSections.map((s) => ({
                    value: entityId(s),
                    label: entityLabel(s),
                    badge: tr('секция', 'section'),
                  })),
                  ...sourceChoices,
                ]}
                showChips
                placeholder={tr('Выберите участников группы…', 'Select group members…')}
                onChange={(next) => patch({ group_members: next })}
              />
            </div>
          )}

          {isDesync && (
            <div
              class="ty-stack"
              style={{
                padding: '12px',
                borderRadius: 'var(--r-btn)',
                border: '1px solid var(--border)',
                background: 'var(--surface)',
              }}
            >
              <strong style={{ fontSize: '13px' }}>
                {tr('Параметры Desync (Adaptive 2.0 / 3.0)', 'Desync Parameters (Adaptive 2.0 / 3.0)')}
              </strong>

              <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Пресет Desync', 'Desync preset')}</span>
                  <Select
                    value={desyncPreset}
                    onChange={(val) => patch({ desync_preset: val })}
                    options={getDesyncPresets()}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Режим Desync', 'Desync mode')}</span>
                  <Select
                    value={asString(draft.desync_mode, 'fake_split')}
                    onChange={(val) => patch({ desync_mode: val })}
                    options={getDesyncModes()}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Метод fooling', 'Fooling method')}</span>
                  <Select
                    value={asString(draft.desync_fooling)}
                    onChange={(val) => patch({ desync_fooling: val })}
                    options={getDesyncFoolingOptions()}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>split_pos</span>
                  <input
                    type="text"
                    class="ty-input"
                    data-field="desync_split_pos"
                    value={asString(draft.desync_split_pos, 'midsld')}
                    placeholder="midsld"
                    onInput={(e) => patch({ desync_split_pos: (e.currentTarget as HTMLInputElement).value })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>Fake TTL</span>
                  <input
                    type="number"
                    min={0}
                    max={64}
                    class="ty-input"
                    value={asNumber(draft.desync_fake_ttl, 0) || ''}
                    placeholder="4"
                    onInput={(e) => patch({ desync_fake_ttl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>Fake SNI</span>
                  <input
                    type="text"
                    class="ty-input"
                    list="ty-fake-sni-list"
                    value={asString(draft.desync_fake_sni)}
                    placeholder="ya.ru"
                    onInput={(e) => patch({ desync_fake_sni: (e.currentTarget as HTMLInputElement).value })}
                  />
                  <datalist id="ty-fake-sni-list">
                    {FAKE_SNI_SUGGESTIONS.map((sni) => (
                      <option key={sni} value={sni} />
                    ))}
                  </datalist>
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px' }}>{tr('Повторы fake', 'Fake repeats')}</span>
                  <input
                    type="number"
                    min={0}
                    max={20}
                    class="ty-input"
                    value={asNumber(draft.desync_repeats, 0) || ''}
                    placeholder="2"
                    onInput={(e) => patch({ desync_repeats: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Задержка split (мс)', 'Split delay (ms)')}</span>
                  <input
                    type="number"
                    min={0}
                    class="ty-input"
                    value={asNumber(draft.desync_split_delay_ms, 0) || ''}
                    placeholder="2"
                    onInput={(e) => patch({ desync_split_delay_ms: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>

                <label class="ty-stack" style={{ gap: '4px' }}>
                  <span style={{ fontSize: '12px', fontWeight: 500 }}>seqovl (B)</span>
                  <input
                    type="number"
                    min={0}
                    max={1400}
                    class="ty-input"
                    value={asNumber(draft.desync_seqovl, 0) || ''}
                    placeholder="0"
                    onInput={(e) => patch({ desync_seqovl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                  />
                </label>
              </div>

              <div style={{ display: 'flex', flexWrap: 'wrap', gap: '14px' }}>
                <Switch
                  checked={asBool(draft.desync_auto_tune, true)}
                  label={tr('Adaptive 3.0 автообучение', 'Adaptive 3.0 auto-tune')}
                  onChange={(next) => patch({ desync_auto_tune: next })}
                />
                <Switch
                  checked={asBool(draft.desync_tlsrec_first, false)}
                  label="tlsrec_first"
                  onChange={(next) => patch({ desync_tlsrec_first: next })}
                />
                <Switch
                  checked={asBool(draft.desync_syndata, false)}
                  label="syndata"
                  onChange={(next) => patch({ desync_syndata: next })}
                />
                <Switch
                  checked={asBool(draft.desync_ipfrag, false)}
                  label="ipfrag"
                  onChange={(next) => patch({ desync_ipfrag: next })}
                />
                <Switch
                  checked={asBool(draft.desync_udp_fake, true)}
                  label={tr('UDP Fake (QUIC / Voice)', 'UDP Fake (QUIC / Voice)')}
                  onChange={(next) => patch({ desync_udp_fake: next })}
                />
              </div>

              {asBool(draft.desync_udp_fake, true) && (
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: '10px' }}>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('Повторы UDP', 'UDP repeats')}</span>
                    <input
                      type="number"
                      min={0}
                      max={20}
                      class="ty-input"
                      value={asNumber(draft.desync_udp_repeats, 0) || ''}
                      onInput={(e) => patch({ desync_udp_repeats: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                    />
                  </label>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('UDP Fake TTL', 'UDP Fake TTL')}</span>
                    <input
                      type="number"
                      min={0}
                      max={64}
                      class="ty-input"
                      value={asNumber(draft.desync_udp_fake_ttl, 0) || ''}
                      onInput={(e) => patch({ desync_udp_fake_ttl: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                    />
                  </label>
                  <label class="ty-stack" style={{ gap: '4px' }}>
                    <span style={{ fontSize: '12px' }}>{tr('Размер udplen (Б)', 'UDP payload (B)')}</span>
                    <input
                      type="number"
                      min={0}
                      max={1472}
                      class="ty-input"
                      value={asNumber(draft.desync_udplen, 0) || ''}
                      onInput={(e) => patch({ desync_udplen: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
                    />
                  </label>
                </div>
              )}

              <ClientHelloPreview
                mode={asString(draft.desync_mode, 'fake_split')}
                splitPos={asString(draft.desync_split_pos, 'midsld')}
                seqovl={asNumber(draft.desync_seqovl, 0)}
                tlsrecFirst={asBool(draft.desync_tlsrec_first, false)}
              />
            </div>
          )}

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Политика при сбое (fail_policy)', 'Fail policy')}</span>
              <Select
                value={asString(draft.fail_policy)}
                onChange={(val) => patch({ fail_policy: val })}
                options={[
                  { value: '', label: tr('По умолчанию', 'Default') },
                  { value: 'block', label: tr('Fail-Closed (Блокировать)', 'Fail-Closed (Block)') },
                  { value: 'direct', label: tr('Fail-Open (Напрямую)', 'Fail-Open (Direct)') },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('IPv6 в секции', 'Section IPv6')}</span>
              <Select
                value={asString(draft.ipv6_support)}
                onChange={(val) => patch({ ipv6_support: val })}
                options={[
                  { value: '', label: tr('Авто', 'Auto') },
                  { value: 'true', label: tr('Включён', 'Enabled') },
                  { value: 'false', label: tr('Отключён', 'Disabled') },
                ]}
              />
            </label>
          </div>
        </div>
      )}

      {tab === 'conditions' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Привязанные условия (condition_refs)', 'Linked conditions (condition_refs)')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.condition_refs)}
              choices={conditionChoices}
              showChips
              placeholder={tr('Выберите условия…', 'Select conditions…')}
              onChange={(next) => patch({ condition_refs: next })}
            />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Оператор объединения', 'Combination operator')}</span>
              <Select
                value={asString(draft.condition_operator, 'or')}
                onChange={(val) => patch({ condition_operator: val })}
                options={[
                  { value: 'or', label: 'OR' },
                  { value: 'and', label: 'AND' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>
                {tr('Булево выражение (опционально)', 'Boolean expression (optional)')}
              </span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.condition_expression)}
                placeholder="cond_a AND NOT cond_b"
                onInput={(e) => patch({ condition_expression: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Доп. серверы / маршрутизируемый DNS', 'Routed DNS servers')}
            </span>
            <div style={{ display: 'flex', gap: '16px', flexWrap: 'wrap', marginBottom: '4px' }}>
              <Switch
                checked={asBool(draft.routed_dns_enabled, false)}
                label={tr('Отдельный DNS для секции', 'Dedicated DNS for section')}
                onChange={(next) => patch({ routed_dns_enabled: next })}
              />
              {asBool(draft.routed_dns_enabled, false) && (
                <Switch
                  checked={asBool(draft.routed_dns_use_global, false)}
                  label={tr('Использовать глобальный DNS', 'Use global DNS')}
                  onChange={(next) => patch({ routed_dns_use_global: next })}
                />
              )}
              <Switch
                checked={asBool(draft.disable_fakeip, false)}
                label={tr('Отключить FakeIP', 'Disable FakeIP')}
                onChange={(next) => patch({ disable_fakeip: next })}
              />
            </div>
            <DynamicList
              values={parseStringList(draft.routed_dns_servers)}
              placeholder="1.1.1.1 / https://dns.google/dns-query"
              onChange={(next) => patch({ routed_dns_servers: next })}
            />
          </div>

          {(['domains', 'ports'] as const).map((k) => (
            <div key={k} class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{k}</span>
              <DynamicList
                values={parseStringList(draft[k])}
                placeholder={k === 'domains' ? 'example.com' : '27015-27050'}
                onChange={(next) => patch({ [k]: next })}
              />
            </div>
          ))}
        </div>
      )}

      {tab === 'servers' && (
        <div class="ty-stack">
          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Источники узлов и подписки (outbound_source_refs)', 'Outbound sources (outbound_source_refs)')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.outbound_source_refs)}
              choices={sourceChoices}
              showChips
              placeholder={tr('Выберите источники…', 'Select sources…')}
              onChange={(next) => patch({ outbound_source_refs: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Балансировщики (balancer_refs)', 'Balancers (balancer_refs)')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.balancer_refs)}
              choices={balancerChoices}
              showChips
              placeholder={tr('Выберите балансировщики…', 'Select balancers…')}
              onChange={(next) => patch({ balancer_refs: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Группы узлов (outbound_group_refs)', 'Outbound groups (outbound_group_refs)')}
            </span>
            <SearchableMultiSelect
              values={parseStringList(draft.outbound_group_refs)}
              choices={groupChoices}
              showChips
              placeholder={tr('Выберите группы…', 'Select groups…')}
              onChange={(next) => patch({ outbound_group_refs: next })}
            />
          </div>

          <div class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Уровни приоритета (outbound_group_levels)', 'Priority levels (outbound_group_levels)')}
            </span>
            <DynamicList
              values={parseStringList(draft.outbound_group_levels)}
              placeholder="lvl1:src_sub_1"
              onChange={(next) => patch({ outbound_group_levels: next })}
            />
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Режим выбора узла', 'Selection mode')}</span>
              <Select
                value={asString(draft.section_selection_mode, 'selector')}
                onChange={(val) => patch({ section_selection_mode: val })}
                options={[
                  { value: 'selector', label: 'Selector' },
                  { value: 'urltest', label: 'URLTest' },
                  { value: 'priority', label: 'Priority' },
                ]}
              />
            </label>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Health URL секции', 'Section health URL')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.section_health_url)}
                placeholder="https://www.gstatic.com/generate_204"
                onInput={(e) => patch({ section_health_url: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          </div>

          <div style={{ display: 'flex', flexWrap: 'wrap', gap: '14px' }}>
            <Switch
              checked={asBool(draft.selector_auto_failover, false)}
              label={tr('Автопереключение при сбое', 'Auto failover')}
              onChange={(next) => patch({ selector_auto_failover: next })}
            />
            <Switch
              checked={asBool(draft.outbound_detour_enabled, false)}
              label={tr('Каскадный detour через секцию', 'Cascade detour via section')}
              onChange={(next) => patch({ outbound_detour_enabled: next })}
            />
          </div>

          {asBool(draft.outbound_detour_enabled, false) && (
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Секция detour', 'Detour section')}</span>
              <Select
                value={asString(draft.outbound_detour_section)}
                onChange={(val) => patch({ outbound_detour_section: val })}
                options={[
                  { value: '', label: '—' },
                  ...otherSections.map((s) => ({ value: entityId(s), label: entityLabel(s) })),
                ]}
              />
            </label>
          )}
        </div>
      )}

      {tab === 'manual' && (
        <div class="ty-stack">
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(220px, 1fr))', gap: '10px' }}>
            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Исходящий интерфейс', 'Bind interface')}</span>
              <input
                type="text"
                class="ty-input"
                value={asString(draft.bind_interface)}
                placeholder="eth0 / wg0"
                onInput={(e) => patch({ bind_interface: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>

            <label class="ty-stack" style={{ gap: '4px' }}>
              <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Локальный Mixed-прокси порт', 'Local mixed proxy port')}</span>
              <input
                type="number"
                min={0}
                max={65535}
                class="ty-input"
                value={asNumber(draft.mixed_proxy_port, 0) || ''}
                onInput={(e) => patch({ mixed_proxy_port: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
              />
            </label>
          </div>

          <Switch
            checked={asBool(draft.mixed_proxy_enabled, false)}
            label={tr('Включить локальный Mixed-прокси', 'Enable local mixed proxy')}
            onChange={(next) => patch({ mixed_proxy_enabled: next })}
          />

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>{tr('Описание', 'Description')}</span>
            <input
              type="text"
              class="ty-input"
              value={asString(draft.description)}
              onInput={(e) => patch({ description: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Записи hosts (по одной на строку)', 'Hosts entries (one per line)')}
            </span>
            <textarea
              class="ty-input"
              rows={3}
              value={asString(draft.dns_hosts)}
              placeholder="1.2.3.4 example.com"
              onInput={(e) => patch({ dns_hosts: (e.currentTarget as HTMLTextAreaElement).value })}
            />
          </label>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Ссылки на списки hosts', 'Hosts list URLs')}
            </span>
            <textarea
              class="ty-input"
              rows={2}
              value={parseStringList(draft.hosts_list_urls).join('\n')}
              placeholder="https://example.com/hosts.txt"
              onInput={(e) =>
                patch({ hosts_list_urls: parseLineList((e.currentTarget as HTMLTextAreaElement).value) })
              }
            />
          </label>

          <label class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px', fontWeight: 500 }}>
              {tr('Ручные аргументы Desync / nfqws', 'Manual Desync / nfqws flags')}
            </span>
            <input
              type="text"
              class="ty-input"
              style={{ fontFamily: 'var(--mono)' }}
              value={asString(draft.nfqws2_opt || draft.nfqws_opt || draft.byedpi_cmd_opts)}
              onInput={(e) => patch({ nfqws2_opt: (e.currentTarget as HTMLInputElement).value })}
            />
          </label>
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          disabled={saving}
          onClick={() => void handleSave()}
        >
          {saving ? tr('Сохранение…', 'Saving…') : tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}
