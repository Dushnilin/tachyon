/* @tachyon-full-only:start */
import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asNumber, asString, TEMP_OVERRIDE_PRESETS, type TempOverrideEntry } from './helpers';

export interface TempOverrideModalProps {
  sectionId: string;
  targetTag: string;
  displayName: string;
  onApplied: (entry?: TempOverrideEntry) => void;
}

function TempOverrideModalBody({
  sectionId,
  targetTag,
  displayName,
  onApplied,
}: TempOverrideModalProps) {
  const [busySecs, setBusySecs] = useState<number | null>(null);

  const applyPreset = async (secs: number) => {
    setBusySecs(secs);
    try {
      const res = await endpoints.sections.setTempOverride({
        section_id: sectionId,
        target_tag: targetTag,
        ttl_secs: secs,
        reason: 'ui',
      });
      const rawOv = res.override as Record<string, unknown> | undefined;
      const entry: TempOverrideEntry | undefined = rawOv
        ? {
            section_id: asString(rawOv.section_id, sectionId),
            section_label: asString(rawOv.section_label) || undefined,
            target_tag: asString(rawOv.target_tag, targetTag),
            revert_tag: asString(rawOv.revert_tag),
            created_at: asNumber(rawOv.created_at, 0),
            expires_at: asNumber(rawOv.expires_at, 0),
            remaining_secs: asNumber(rawOv.remaining_secs, secs),
            ttl_secs: asNumber(rawOv.ttl_secs, secs),
            reason: asString(rawOv.reason, 'ui'),
          }
        : undefined;
      showToast(
        tr(
          'Временное переключение применено с автовозвратом',
          'Temporary switch applied with automatic revert',
        ),
        'success',
      );
      onApplied(entry);
      closeModal('temp-override-modal');
    } catch (err) {
      showToast(
        err instanceof Error
          ? err.message
          : tr('Не удалось применить временное закрепление', 'Failed to set temporary override'),
        'error',
      );
    } finally {
      setBusySecs(null);
    }
  };

  return (
    <div class="ty-stack" data-temp-override-modal={targetTag}>
      <p class="ty-muted" style={{ margin: 0, fontSize: '12.5px' }}>
        {`${displayName || targetTag} — ${tr(
          'выберите, сколько этот узел будет активен до автоматического возврата к предыдущему или автовыбору.',
          'Select how long this node stays active before automatically returning to your previous or Priority selection.',
        )}`}
      </p>

      <div class="tachyon-temp-override-presets">
        {TEMP_OVERRIDE_PRESETS.map((preset) => (
          <button
            key={preset.secs}
            type="button"
            class="btn btn-primary"
            style={{ minWidth: '78px' }}
            data-temp-override-secs={preset.secs}
            disabled={busySecs !== null}
            onClick={() => void applyPreset(preset.secs)}
          >
            {busySecs === preset.secs ? '...' : tr(preset.labelRu, preset.labelEn)}
          </button>
        ))}
      </div>

      <ModalActions>
        <button type="button" class="btn" disabled={busySecs !== null} onClick={() => closeModal('temp-override-modal')}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openTempOverrideModal(
  sectionId: string,
  targetTag: string,
  displayName: string,
  onApplied: (entry?: TempOverrideEntry) => void,
): void {
  openModal({
    id: 'temp-override-modal',
    title: tr('Срок временного переключения', 'Temporary switch duration'),
    size: 'sm',
    content: (
      <TempOverrideModalBody
        sectionId={sectionId}
        targetTag={targetTag}
        displayName={displayName}
        onApplied={onApplied}
      />
    ),
  });
}
/* @tachyon-full-only:end */
