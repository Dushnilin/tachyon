// @ts-nocheck
/* eslint-disable */
export function shouldShowLoadingForRestoredAction(state: {
  running?: boolean;
}) {
  return state.running === true;
}
