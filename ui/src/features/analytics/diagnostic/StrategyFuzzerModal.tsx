/* @tachyon-full-only:start */
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import type { FuzzerModalOptions } from '../modals/fuzzerTypes';

export function openStrategyFuzzerModal(options?: FuzzerModalOptions): void {
  void import('../modals/StrategyFuzzerModal')
    .then((mod) => {
      mod.openStrategyFuzzerModal(options);
    })
    .catch(() => {
      showToast(
        tr('Не удалось открыть подбор стратегии', 'Failed to open strategy fuzzer'),
        'error',
      );
    });
}
/* @tachyon-full-only:end */
