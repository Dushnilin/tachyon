import { useState } from 'preact/hooks';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import {
  prettyBytes,
  type AutoGroupInfo,
  type DashboardSectionItem,
  type SectionMemberItem,
  type TempOverrideEntry,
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
  onEditSection?: (section: DashboardSectionItem) => void;
  onOpenRoutes: () => void;
  onSwitchSection?: (section: DashboardSectionItem) => void;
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
  onEditSection,
  onOpenRoutes,
  onSwitchSection,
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
              onClick={() => {
                setActiveId(sec.id);
                onSwitchSection?.(sec);
              }}
            >
              {sec.label}
            </button>
          ))}
        </div>
      )}

      <div class="tachyon-sec-modal__kpi-bar" style={{ fontVariantNumeric: 'tabular-nums' }}>
        <div class="tachyon-sec-modal__kpi-tile">
          <small>{tr('Активный узел', 'Active node')}</small>
          <strong style={{ fontSize: '12.5px', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
            {current.activeNodeLabel || current.activeTag || '—'}
          </strong>
        </div>
        <div class="tachyon-sec-modal__kpi-tile">
          <small>{tr('Задержка', 'Latency')}</small>
          <strong>
            <span class={`badge ${current.latencyMs > 0 ? (current.latencyMs < 180 ? 'badge-ok' : current.latencyMs < 350 ? 'badge-warn' : 'badge-danger') : 'badge-off'}`}>
              {current.latencyMs > 0 ? `${Math.round(current.latencyMs)} ms` : '—'}
            </span>
          </strong>
        </div>
        <div class="tachyon-sec-modal__kpi-tile">
          <small>{tr('Соединения', 'Connections')}</small>
          <strong style={{ fontSize: '13px' }}>{current.hideTrafficAndConns ? '—' : current.connections}</strong>
        </div>
        <div class="tachyon-sec-modal__kpi-tile">
          <small>{tr('Трафик', 'Traffic')}</small>
          <strong style={{ fontSize: '12.5px' }}>
            {current.hideTrafficAndConns ? '—' : prettyBytes(current.download + current.upload)}
          </strong>
        </div>
      </div>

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
        onEditSection={onEditSection}
        onOpenRoutes={onOpenRoutes}
      />

      <ModalActions>
        <button
          type="button"
          class="btn btn-primary"
          onClick={() => {
            closeModal('section-inspector');
            if (onEditSection) onEditSection(current);
            else onOpenRoutes();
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
  const renderModalContent = (sectionId: string) => (
    <SectionInspectorModalBody
      {...props}
      initialSectionId={sectionId}
      onSwitchSection={(nextSec) => {
        openModal({
          id: 'section-inspector',
          title: nextSec.label || tr('Секция маршрутизации', 'Routing Section'),
          size: 'xl',
          content: renderModalContent(nextSec.id),
        });
      }}
    />
  );
  openModal({
    id: 'section-inspector',
    title: sec ? `${sec.label}` : tr('Секция маршрутизации', 'Routing Section'),
    size: 'xl',
    content: renderModalContent(props.initialSectionId),
  });
}
