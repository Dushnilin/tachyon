// @ts-nocheck
/* eslint-disable */
export type CorePanelWsChannel = 'traffic' | 'connections' | 'logs';

export function getCorePanelWsUrl(
  channel: CorePanelWsChannel,
  query?: string,
): string {
  if (typeof window === 'undefined' || !window.location?.host) {
    return '';
  }
  const wsProto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const cleanQuery = query ? query.replace(/^\?+/, '') : '';
  return `${wsProto}//${window.location.host}/api/core/ws/${channel}${cleanQuery ? `?${cleanQuery}` : ''}`;
}
