/* @tachyon-full-only:start */
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';

export function openAiDoctorModal(options?: { autoRun?: boolean }): void {
  void import('../modals/AiDoctorModal')
    .then((mod) => {
      mod.openAiDoctorModal(options);
    })
    .catch(() => {
      showToast(tr('Не удалось открыть AI Doctor', 'Failed to open AI Doctor'), 'error');
    });
}

export function openAiChatModal(): void {
  void import('../modals/AiChatModal')
    .then((mod) => {
      mod.openAiChatModal();
    })
    .catch(() => {
      showToast(tr('Не удалось открыть AI Чат', 'Failed to open AI Chat'), 'error');
    });
}
/* @tachyon-full-only:end */
