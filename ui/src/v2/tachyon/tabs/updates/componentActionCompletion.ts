// @ts-nocheck
/* eslint-disable */
import type { Tachyon } from '../../types';

export function shouldApplyCompletedComponentActionResult(
  result: Pick<Tachyon.ComponentActionResult, 'action'>,
  notify: boolean,
) {
  return result.action !== 'check_update' || notify;
}

export function isNoOpInstallResult(
  result: Pick<Tachyon.ComponentActionResult, 'action' | 'changed'>,
) {
  if (result.action !== 'install') {
    return false;
  }
  return result.changed === false || Number(result.changed) === 0;
}
