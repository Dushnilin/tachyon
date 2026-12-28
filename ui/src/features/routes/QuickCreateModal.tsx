import { useState } from 'preact/hooks';
import type { JsonRecord } from '../../api/types';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { getSourceTypeChoices } from './types';

export interface SectionQuickTemplate {
  id: string;
  ru: string;
  en: string;
  badge: string;
  draft: JsonRecord;
}

const RAW_SECTION_TPLS: readonly (readonly [string, string, string, string, string, JsonRecord])[] = [
  ['proxy', 'Прокси-секция', 'Proxy section', 'Proxy', 'proxy', { label: '' }],
  ['desync', 'Desync (фрагментация)', 'Desync', 'Desync', 'desync', { label: 'Desync', desync_preset: 'auto', desync_auto_tune: true }],
  ['cs2_faceit', 'CS2 / FACEIT (WAN)', 'CS2 / FACEIT', 'Game', 'direct', { label: 'CS2 / FACEIT', domains: ['faceit.com', 'steampowered.com', 'steamserver.net'], ports: ['27015-27050', '3478', '4379-4380'] }],
  ['discord_desync', 'Discord (Desync + голос)', 'Discord Desync', 'Voice', 'desync', { label: 'Discord Desync', desync_preset: 'multi_disorder', desync_auto_tune: true, community_lists: ['discord', 'discord_voice'] }],
  ['cs2_udp_desync', 'CS2 / UDP Desync (GT1-GT4)', 'CS2 / UDP Desync', 'UDP', 'desync', { label: 'CS2 UDP Desync', desync_preset: 'udp_gaming', desync_auto_tune: false, desync_udp_fake: 2, desync_udp_out_range: 'a1-4', ports: ['27015-27050', '3478', '4379-4380'] }],
  ['warp_auto', 'WARP Auto (подбор слотов)', 'WARP Auto', 'WARP', 'warp', { label: 'WARP Auto', warp_auto_protocol: 'auto' }],
  ['bypass', 'Прямой выход (Bypass)', 'Direct Bypass', 'Direct', 'direct', { label: 'Bypass' }],
  ['block', 'Блокировка трафика', 'Block traffic', 'Block', 'block', { label: 'Block' }],
  ['dns', 'DNS провайдера (WAN ISP)', 'ISP DNS (WAN)', 'DNS', 'dns', { label: 'WAN ISP DNS', routed_dns_enabled: true, dns_use_wan: true }],
];

export const SECTION_QUICK_TEMPLATES: readonly SectionQuickTemplate[] = RAW_SECTION_TPLS.map(
  ([id, ru, en, badge, act, extra]) => ({
    id,
    ru,
    en,
    badge,
    draft: { connection_type: act, action: act, ...extra },
  }),
);

function QuickCreateSectionBody({ modalId, onPick }: { modalId: string; onPick: (d: JsonRecord) => void }) {
  return (
    <div class="ty-stack" data-quick-create-sections>
      <div class="ty-quick-template-grid">
        {SECTION_QUICK_TEMPLATES.map((tpl) => (
          <button
            key={tpl.id}
            type="button"
            class="ty-quick-template-card"
            data-quick-template={tpl.id}
            onClick={() => { closeModal(modalId); onPick({ ...tpl.draft }); }}
          >
            <div class="ty-row" style={{ justifyContent: 'space-between', width: '100%' }}>
              <strong>{tr(tpl.ru, tpl.en)}</strong>
              <span class="tachyon-studio-badge tachyon-studio-badge--proto">{tpl.badge}</span>
            </div>
          </button>
        ))}
      </div>
      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>{tr('Отмена', 'Cancel')}</button>
      </ModalActions>
    </div>
  );
}

export const CONDITION_QUICK_TEMPLATES: readonly SectionQuickTemplate[] = [
  { id: 'services', ru: 'Сервисы (.trs списки)', en: 'Services (.trs lists)', badge: 'TRS', draft: { name: 'Services', condition_type: 'atomic', community_lists: ['youtube', 'discord'] } },
  { id: 'domains_ips', ru: 'Свои домены и IP/CIDR', en: 'Custom domains & IPs', badge: 'LIST', draft: { name: 'Domains & IPs', condition_type: 'atomic', domains: [], user_subnets: [] } },
  { id: 'composite', ru: 'Составное условие (AND/OR/NOT)', en: 'Composite (AND/OR/NOT)', badge: 'LOGIC', draft: { name: 'Composite Rule', condition_type: 'composite', operator: 'all', children: [] } },
];

export const BALANCER_QUICK_TEMPLATES: readonly SectionQuickTemplate[] = [
  { id: 'urltest', ru: 'URLTest (минимальный пинг)', en: 'URLTest (lowest ping)', badge: 'PING', draft: { name: 'Fastest URLTest', balancer_type: 'urltest', mode: 'least_test', check_interval: 180, tolerance: 50 } },
  { id: 'stability', ru: 'Stability (устойчивый)', en: 'Stability (low jitter)', badge: 'STABLE', draft: { name: 'Stable Pool', balancer_type: 'urltest', mode: 'stability', check_interval: 120, tolerance: 80 } },
  { id: 'sticky', ru: 'Sticky (привязка сессии)', en: 'Sticky (session hash)', badge: 'HASH', draft: { name: 'Sticky Pool', balancer_type: 'urltest', mode: 'sticky', sticky_hash: 'source_ip' } },
  { id: 'least_load', ru: 'Least Load (нагрузка)', en: 'Least Load', badge: 'LOAD', draft: { name: 'Least Load Pool', balancer_type: 'urltest', mode: 'least_load' } },
  { id: 'weighted', ru: 'Weighted (веса)', en: 'Weighted', badge: 'WEIGHT', draft: { name: 'Weighted Pool', balancer_type: 'urltest', mode: 'weighted' } },
  { id: 'priority', ru: 'Priority (уровни приоритета)', en: 'Priority tiers', badge: 'TIER', draft: { name: 'Priority Failover', balancer_type: 'priority', mode: 'priority' } },
];

function QuickCreateGenericBody({
  modalId,
  templates,
  testAttr,
  onPick,
}: {
  modalId: string;
  templates: readonly SectionQuickTemplate[];
  testAttr: string;
  onPick: (d: JsonRecord) => void;
}) {
  return (
    <div class="ty-stack" data-quick-create={testAttr}>
      <div class="ty-quick-template-grid">
        {templates.map((tpl) => (
          <button
            key={tpl.id}
            type="button"
            class="ty-quick-template-card"
            data-quick-template={tpl.id}
            onClick={() => { closeModal(modalId); onPick({ ...tpl.draft }); }}
          >
            <div class="ty-row" style={{ justifyContent: 'space-between', width: '100%' }}>
              <strong>{tr(tpl.ru, tpl.en)}</strong>
              <span class="tachyon-studio-badge tachyon-studio-badge--proto">{tpl.badge}</span>
            </div>
          </button>
        ))}
      </div>
      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>{tr('Отмена', 'Cancel')}</button>
      </ModalActions>
    </div>
  );
}

function QuickCreateOutboundBody({ modalId, onPick }: { modalId: string; onPick: (t: string) => void }) {
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const baseChoices = getSourceTypeChoices();
  const choices = [
    ...baseChoices,
    ...(baseChoices.some((c) => c.value === 'warp_auto')
      ? []
      : [{ value: 'warp_auto', label: 'WARP Auto (scanner)' }]),
    { value: 'cs2_udp_desync', label: 'CS2 UDP Desync (GT1-GT4)' },
  ].filter((c) => !q || c.label.toLowerCase().includes(q) || c.value.includes(q));
  return (
    <div class="ty-stack" data-quick-create-outbounds>
      <input
        type="text"
        class="ty-input"
        data-quick-outbound-search
        placeholder={tr('Поиск протокола…', 'Search protocol…')}
        value={query}
        onInput={(ev) => setQuery((ev.currentTarget as HTMLInputElement).value)}
      />
      <div class="ty-quick-template-grid" style={{ maxHeight: '340px', overflowY: 'auto' }}>
        {choices.map((item) => (
          <button
            key={item.value}
            type="button"
            class="ty-quick-template-card"
            data-quick-source-type={item.value}
            onClick={() => { closeModal(modalId); onPick(item.value); }}
          >
            <strong>{item.label}</strong>
            <span class="ty-muted mono" style={{ fontSize: '11px' }}>{item.value}</span>
          </button>
        ))}
      </div>
      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>{tr('Отмена', 'Cancel')}</button>
      </ModalActions>
    </div>
  );
}

export function openQuickCreateSectionModal(onPick: (draft: JsonRecord) => void): void {
  openModal({
    id: 'quick-create-section',
    title: tr('Быстрое создание секции', 'Quick Create Section'),
    size: 'lg',
    content: <QuickCreateSectionBody modalId="quick-create-section" onPick={onPick} />,
  });
}

export function openQuickCreateOutboundModal(onPick: (sourceType: string) => void): void {
  openModal({
    id: 'quick-create-outbound',
    title: tr('Выбор типа подключения', 'Select Outbound Type'),
    size: 'lg',
    content: <QuickCreateOutboundBody modalId="quick-create-outbound" onPick={onPick} />,
  });
}

export function openQuickCreateConditionModal(onPick: (draft: JsonRecord) => void): void {
  openModal({
    id: 'quick-create-condition',
    title: tr('Быстрое создание условия', 'Quick Create Condition'),
    size: 'lg',
    content: (
      <QuickCreateGenericBody
        modalId="quick-create-condition"
        templates={CONDITION_QUICK_TEMPLATES}
        testAttr="conditions"
        onPick={onPick}
      />
    ),
  });
}

export function openQuickCreateBalancerModal(onPick: (draft: JsonRecord) => void): void {
  openModal({
    id: 'quick-create-balancer',
    title: tr('Быстрое создание балансировщика', 'Quick Create Balancer'),
    size: 'lg',
    content: (
      <QuickCreateGenericBody
        modalId="quick-create-balancer"
        templates={BALANCER_QUICK_TEMPLATES}
        testAttr="balancers"
        onPick={onPick}
      />
    ),
  });
}
