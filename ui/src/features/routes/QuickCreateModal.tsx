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

export const SECTION_QUICK_TEMPLATES: readonly SectionQuickTemplate[] = [
  { id: 'proxy', ru: 'Прокси-секция', en: 'Proxy section', badge: 'Proxy', draft: { label: '', connection_type: 'proxy', action: 'proxy' } },
  { id: 'desync', ru: 'Desync (фрагментация)', en: 'Desync', badge: 'Desync', draft: { label: 'Desync', connection_type: 'desync', action: 'desync', desync_preset: 'auto', desync_auto_tune: true } },
  { id: 'cs2_faceit', ru: 'CS2 / FACEIT (WAN)', en: 'CS2 / FACEIT', badge: 'Game', draft: { label: 'CS2 / FACEIT', connection_type: 'direct', action: 'direct', domains: ['faceit.com', 'steampowered.com', 'steamserver.net'], ports: ['27015-27050', '3478', '4379-4380'] } },
  { id: 'discord_desync', ru: 'Discord (Desync + голос)', en: 'Discord Desync', badge: 'Voice', draft: { label: 'Discord Desync', connection_type: 'desync', action: 'desync', desync_preset: 'multisplit', desync_auto_tune: true, community_lists: ['discord', 'discord_voice'] } },
  { id: 'bypass', ru: 'Прямой выход (Bypass)', en: 'Direct Bypass', badge: 'Direct', draft: { label: 'Bypass', connection_type: 'direct', action: 'direct' } },
  { id: 'block', ru: 'Блокировка трафика', en: 'Block traffic', badge: 'Block', draft: { label: 'Block', connection_type: 'block', action: 'block' } },
  { id: 'dns', ru: 'DNS провайдера (WAN ISP)', en: 'ISP DNS (WAN)', badge: 'DNS', draft: { label: 'WAN ISP DNS', connection_type: 'dns', action: 'dns', routed_dns_enabled: true, dns_use_wan: true } },
];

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

function QuickCreateOutboundBody({ modalId, onPick }: { modalId: string; onPick: (t: string) => void }) {
  const [query, setQuery] = useState('');
  const q = query.trim().toLowerCase();
  const choices = getSourceTypeChoices().filter((c) => !q || c.label.toLowerCase().includes(q) || c.value.includes(q));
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
