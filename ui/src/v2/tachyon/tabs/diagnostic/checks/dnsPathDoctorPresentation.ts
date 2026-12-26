// @ts-nocheck
/* eslint-disable */
import { hasEditionFeature } from '../../../helpers/edition';
import type { IDiagnosticsChecksItem } from '../../../services';
import type { Tachyon } from '../../../types';

type DnsCheckState = 'error' | 'success' | 'warning';

export function applyDnsPathPresentation(
  data: Tachyon.DnsCheckResult,
  state: DnsCheckState,
  description: string,
): { state: DnsCheckState; description: string } {
  if (!hasEditionFeature('monitoring_full')) {
    return { state, description };
  }
  const pathCls = data.dns_path_classification;
  const clsLower = pathCls ? pathCls.toLowerCase() : '';
  const truncatedUnresolved =
    clsLower === 'truncated' && !data.dns_path_tcp_fallback_ok;
  const pathBad =
    Boolean(data.fakeip_collision) ||
    (Boolean(clsLower) &&
      !['ok', 'fakeip_mapped', 'unknown'].includes(clsLower)) ||
    truncatedUnresolved;
  const effectiveState: DnsCheckState =
    data.fakeip_collision ||
    clsLower === 'servfail' ||
    clsLower === 'refused' ||
    clsLower === 'timeout' ||
    truncatedUnresolved
      ? state === 'success'
        ? 'warning'
        : state
      : state;
  const effectiveDescription = pathBad
    ? `${description} (${pathCls || 'fakeip_collision'})`
    : description;

  return {
    state: effectiveState,
    description: effectiveDescription,
  };
}

export function getDnsPathDoctorItems(
  data: Tachyon.DnsCheckResult,
): IDiagnosticsChecksItem[] {
  if (!hasEditionFeature('monitoring_full') || !data.dns_path_classification) {
    return [];
  }
  const clsLower = data.dns_path_classification.toLowerCase();
  const isWarn =
    Boolean(data.fakeip_collision) ||
    !['ok', 'fakeip_mapped', 'unknown'].includes(clsLower);
  const tcpSuffix =
    data.dns_path_tcp_fallback_ok === true
      ? ' (TCP fallback OK)'
      : data.dns_path_tcp_fallback_ok === false
        ? ' (TCP fallback failed)'
        : '';
  return [
    {
      state: isWarn ? 'warning' : 'success',
      key: _('DNS Path Doctor'),
      value: `${data.dns_path_classification}${tcpSuffix}${
        data.fakeip_collision ? ' (FakeIP CIDR collision)' : ''
      }`,
    },
  ];
}
