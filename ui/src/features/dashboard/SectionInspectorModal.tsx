import { useState } from 'preact/hooks';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import type {
  AutoGroupInfo,
  DashboardSectionItem,
  SectionMemberItem,
  TempOverrideEntry,
} from './helpers';
import { SectionAccordion } from './SectionAccordion';

export interface SectionInspectorModalProps {
  initialSectionId: string;
  sections: DashboardSectionItem[];
  showHidden?: boolean;
  selectorSwitchingTag?: string | null;
  tempOverrides?: TempOverrideEntry[];
  exitProbes?: Map<string, { loading?: boolean; country?: string; ip?: string; error?: string }>;
  onSelectNode: (sectionId: string, tag: string) => void;
  onTestSectionLatency: (section: DashboardSectionItem) => void;
  onTestNodeLatency: (sectionId: string, tag: string) => void;
  onRefreshSubs: (sectionId: string, sourceId?: string) => void;
  onCopyNodeLink: (sectionId: string, tag: string) => void;
  onPinSites: (section: DashboardSectionItem, member: SectionMemberItem) => void;
  onTempOverride?: (section: DashboardSectionItem, member: SectionMemberItem) => void;
  onClearTempOverride?: (sectionId: string) => void;
  onProbeExitCountry: (tag: string) => void;
  onOpenAutoGroupDetails: (section: DashboardSectionItem, group: AutoGroupInfo) => void;
  onOpenCondition?: (condId: string) => void;
  onOpenRoutes: () => void;
}

function SectionInspectorModalBody({
  initialSectionId,
  sections,
  showHidden,
  selectorSwitchingTag,
  tempOverrides,
  exitProbes,
  onSelectNode,
  onTestSectionLatency,
  onTestNodeLatency,
  onRefreshSubs,
  onCopyNodeLink,
  onPinSites,
  onTempOverride,
  onClearTempOverride,
  onProbeExitCountry,
  onOpenAutoGroupDetails,
  onOpenCondition,
  onOpenRoutes,
}: SectionInspectorModalProps) {
  const [activeId, setActiveId] = useState(initialSectionId);
  const current = sections.find((s) => s.id === activeId) ?? sections[0];
  if (!current) return null;

  const activeOverride = tempOverrides?.find(
    (o) => o.section_id === current.id || o.section_id === current.name,
  );

  return (
    <div id="tachyon-section-inspector-modal" class="tachyon-section-inspector-modal ty-stack">
      {sections.length > 1 && (
        <div class="tachyon-sec-modal__switcher">
          {sections.map((sec) => (
            <button
              key={sec.id}
              type="button"
              class={`tachyon-sec-modal__switch-pill${sec.id === current.id ? ' is-active' : ''}`}
              onClick={() => setActiveId(sec.id)}
            >
              {sec.label}
            </button>
          ))}
        </div>
      )}

      <SectionAccordion
        key={current.id}
        section={current}
        inModal={true}
        showHidden={showHidden}
        selectorSwitchingTag={selectorSwitchingTag}
        tempOverride={activeOverride ?? null}
        exitProbes={exitProbes}
        onSelectNode={onSelectNode}
        onTestSectionLatency={onTestSectionLatency}
        onTestNodeLatency={onTestNodeLatency}
        onRefreshSubs={onRefreshSubs}
        onCopyNodeLink={onCopyNodeLink}
        onPinSites={onPinSites}
        onTempOverride={onTempOverride}
        onClearTempOverride={onClearTempOverride}
        onProbeExitCountry={onProbeExitCountry}
        onOpenAutoGroupDetails={onOpenAutoGroupDetails}
        onOpenCondition={onOpenCondition}
        onOpenRoutes={onOpenRoutes}
      />

      <ModalActions>
        <button
          type="button"
          class="btn btn-primary"
          onClick={() => {
            closeModal('section-inspector');
            onOpenRoutes();
          }}
        >
          {tr('Настроить секцию и правила →', 'Configure section & rules →')}
        </button>
        <button type="button" class="btn" onClick={() => closeModal('section-inspector')}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openSectionInspectorModal(props: SectionInspectorModalProps): void {
  const sec = props.sections.find((s) => s.id === props.initialSectionId) ?? props.sections[0];
  openModal({
    id: 'section-inspector',
    title: sec ? `${sec.label}` : tr('Секция маршрутизации', 'Routing Section'),
    size: 'xl',
    content: <SectionInspectorModalBody {...props} />,
  });
}
