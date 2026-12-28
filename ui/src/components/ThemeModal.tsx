import { tr } from '../i18n';
import { openModal } from '../store/modalStore';
import {
  applyAndBroadcastTheme,
  openThemeBuilderLazy,
  subscribeActiveTheme,
  useActiveTheme,
} from '../theme/activeTheme';
import { ThemePickerPanel } from './ThemePickerPanel';

export {
  applyAndBroadcastTheme,
  openThemeBuilderLazy,
  subscribeActiveTheme,
  useActiveTheme,
};

export function ThemeModalContent() {
  return <ThemePickerPanel />;
}

export function openThemeModal(): string {
  return openModal({
    id: 'tachyon-theme-modal',
    title: tr('Оформление и темы', 'Appearance & Themes'),
    size: 'lg',
    content: <ThemeModalContent />,
  });
}
