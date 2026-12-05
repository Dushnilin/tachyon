import { renderButton } from '../../../partials';
import {
  getComponentCardTitle,
  type ComponentActionButton,
} from './cardDefinitions';

export function shouldConfirmComponentAction(
  action: Pick<ComponentActionButton, 'action'>,
): boolean {
  return action.action === 'reinstall' || action.action === 'remove';
}

export function confirmReinstallAction(
  action: ComponentActionButton,
  onConfirm: () => void,
): void {
  const cardTitle = getComponentCardTitle(action.component);
  const isRemove = action.action === 'remove';
  const cancelBtn = renderButton({
    text: _('Cancel'),
    onClick: () => ui.hideModal(),
  });
  const confirmBtn = renderButton({
    classNames: [isRemove ? 'cbi-button-negative' : 'cbi-button-save'],
    text: isRemove ? _('Remove') : _('Reinstall'),
    onClick: () => {
      ui.hideModal();
      onConfirm();
    },
  });

  const modalBody = E('div', { class: 'tachyon-update-confirm-modal' }, [
    E(
      'p',
      { style: 'margin: 0 0 16px; line-height: 1.5;' },
      isRemove
        ? _(
            'Remove this optional component package? Built-in functionality continues to work.',
          )
        : _(
            'Reinstall the current component package? The service will restart briefly during installation.',
          ),
    ),
    E(
      'div',
      {
        class: 'right',
        style: 'display: flex; justify-content: flex-end; gap: 8px;',
      },
      [cancelBtn, confirmBtn],
    ),
  ]);

  ui.showModal(
    `${isRemove ? _('Remove') : _('Reinstall')} ${cardTitle}`,
    modalBody,
  );
}
