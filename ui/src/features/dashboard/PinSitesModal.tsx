import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { appStore } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asString, getPinnedDomainsForMember, type DashboardSectionItem, type SectionMemberItem } from './helpers';

const QUICK_SERVICES: ReadonlyArray<{ key: string; label: string }> = [
  { key: '2ip.ru', label: '2ip.ru' },
  { key: 'chatgpt.com', label: 'ChatGPT' },
  { key: 'claude.ai', label: 'Claude' },
  { key: 'gemini.google.com', label: 'Gemini' },
  { key: 'netflix.com', label: 'Netflix' },
  { key: 'spotify.com', label: 'Spotify' },
  { key: 'youtube.com', label: 'YouTube' },
  { key: 'instagram.com', label: 'Instagram' },
];

export interface PinSitesModalProps {
  section: DashboardSectionItem;
  member: SectionMemberItem;
  onSaved?: (nextRules: string[]) => void;
}

function PinSitesModalBody({ section, member, onSaved }: PinSitesModalProps) {
  const initialDomains = getPinnedDomainsForMember(section.serverDomainRules, member);
  const [text, setText] = useState(initialDomains.join('\n'));
  const [saving, setSaving] = useState(false);

  const serverTitle = member.prefix ? `[${member.prefix}] ${member.label}` : member.label;

  const addQuick = (domain: string) => {
    const current = text
      .split(/[\s,;]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (!current.includes(domain)) {
      current.push(domain);
      setText(current.join('\n'));
    }
  };

  const saveRules = async (domainsText: string) => {
    const uniqueTokens = Array.from(
      new Set(
        domainsText
          .split(/[\s,;]+/)
          .map((s) => s.trim().toLowerCase())
          .filter(Boolean),
      ),
    );
    const rawSections = Array.isArray(appStore.getState().store?.sections)
      ? (appStore.getState().store?.sections as JsonRecord[])
      : [];
    const rawSection = rawSections.find((s) => asString(s.id) === section.id);
    if (!rawSection) {
      showToast(tr('Секция не найдена', 'Section not found'), 'error');
      return;
    }

    const existing = Array.isArray(rawSection.server_domain_rules)
      ? rawSection.server_domain_rules.map((x) => asString(x).trim()).filter(Boolean)
      : [];
    const tokenSet = new Set(uniqueTokens);
    const otherEntries: string[] = [];

    for (const entry of existing) {
      const eq = entry.indexOf('=');
      if (eq <= 0) continue;
      const srvKey = entry.slice(0, eq).trim();
      const srvLower = srvKey.toLowerCase();
      if (srvKey === member.tag || srvLower === member.label.toLowerCase()) {
        continue;
      }
      const remaining = entry
        .slice(eq + 1)
        .split(/[,\s]+/)
        .map((d) => d.trim())
        .filter((d) => d && !tokenSet.has(d.toLowerCase()));
      if (remaining.length > 0) {
        otherEntries.push(`${srvKey}=${remaining.join(', ')}`);
      }
    }

    if (uniqueTokens.length > 0) {
      otherEntries.push(`${member.tag}=${uniqueTokens.join(', ')}`);
    }

    setSaving(true);
    try {
      await endpoints.sections.save({ ...rawSection, server_domain_rules: otherEntries });
      const rawCondRefs = Array.isArray(rawSection.condition_refs)
        ? rawSection.condition_refs.map((c) => asString(c).trim()).filter(Boolean)
        : [];
      if (rawCondRefs.length === 1) {
        const rawConds = Array.isArray(appStore.getState().store?.conditions)
          ? (appStore.getState().store?.conditions as JsonRecord[])
          : [];
        const targetCond = rawConds.find((c) => asString(c.id) === rawCondRefs[0]);
        if (targetCond) {
          await endpoints.conditions.save({ ...targetCond, server_domain_rules: otherEntries });
        }
      }
      const freshStore = await endpoints.store.get();
      appStore.setState({ store: freshStore });
      onSaved?.(otherEntries);
      showToast(
        uniqueTokens.length > 0
          ? tr(
              `Привязано сайтов к серверу «${serverTitle}»: ${uniqueTokens.length}. Применяем маршрут...`,
              `Pinned ${uniqueTokens.length} site(s) to "${serverTitle}". Applying route...`,
            )
          : tr(
              `Привязка сайтов для сервера «${serverTitle}» очищена.`,
              `Cleared pinned sites for "${serverTitle}".`,
            ),
        'success',
      );
      closeModal('pin-sites-modal');
      void endpoints.core.reload().catch(() => {});
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'), 'error');
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack" data-pin-sites-modal={member.tag}>
      <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
        {tr(
          `Сайты и geosite-категории, которые будут направляться строго через «${serverTitle}».`,
          `Domains and geosite rules routed strictly through "${serverTitle}".`,
        )}
      </p>

      <textarea
        class="ty-textarea mono"
        rows={5}
        placeholder={'2ip.ru\nchatgpt.com\nnetflix.com\nspotify.com\ncommunity:openai'}
        value={text}
        onInput={(ev) => setText((ev.currentTarget as HTMLTextAreaElement).value)}
      />

      <div class="tachyon-pin-quick-chips">
        {QUICK_SERVICES.map((svc) => (
          <button
            key={svc.key}
            type="button"
            class="btn btn-sm tachyon-pin-quick-chip"
            data-pin-quick={svc.key}
            onClick={() => addQuick(svc.key)}
          >
            + {svc.label}
          </button>
        ))}
      </div>

      <ModalActions>
        {initialDomains.length > 0 && (
          <button
            type="button"
            class="btn"
            disabled={saving}
            onClick={() => {
              setText('');
              void saveRules('');
            }}
          >
            {tr('Очистить', 'Clear')}
          </button>
        )}
        <button type="button" class="btn" disabled={saving} onClick={() => closeModal('pin-sites-modal')}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button type="button" class="btn btn-primary" disabled={saving} onClick={() => void saveRules(text)}>
          {saving ? tr('Сохранение...', 'Saving...') : tr('Сохранить и применить', 'Save & Apply')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openPinSitesToServerModal(
  section: DashboardSectionItem,
  member: SectionMemberItem,
  onSaved?: (nextRules: string[]) => void,
): void {
  const title = member.prefix ? `[${member.prefix}] ${member.label}` : member.label;
  openModal({
    id: 'pin-sites-modal',
    title: `${tr('Закрепить сайты', 'Pin sites')}: ${title}`,
    size: 'md',
    content: <PinSitesModalBody section={section} member={member} onSaved={onSaved} />,
  });
}
