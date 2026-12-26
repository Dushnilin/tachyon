// @ts-nocheck
/* eslint-disable */
import type { Tachyon } from '../../../types';
import { getMeta } from '../helpers/getMeta';
import { applyDnsPathPresentation } from './dnsPathDoctorPresentation';

type DnsCheckState = 'error' | 'success' | 'warning';

export function getDnsCheckPresentation(data: Tachyon.DnsCheckResult) {
  const dhcpManagedManually = Boolean(data.dont_touch_dhcp);
  const dhcpCheckOk = dhcpManagedManually || Boolean(data.dhcp_config_status);

  const allGood =
    Boolean(data.dns_on_router) &&
    dhcpCheckOk &&
    Boolean(data.bootstrap_dns_status) &&
    Boolean(data.dns_status);

  const atLeastOneGood =
    Boolean(data.dns_on_router) ||
    dhcpCheckOk ||
    Boolean(data.bootstrap_dns_status) ||
    Boolean(data.dns_status);

  const meta = getMeta({ atLeastOneGood, allGood });
  // Manual DHCP mode (`dont_touch_dhcp`) is a valid configuration when an
  // external resolver (e.g. AdGuard Home on :53) sits in front of router DNS.
  // When every other DNS check passes, keep the group healthy instead of
  // downgrading the whole DNS group to warning.
  const state: DnsCheckState = meta.state;
  const description =
    dhcpManagedManually && meta.state === 'success'
      ? _('Checks passed with manual DHCP')
      : meta.description;

  const dhcpItemState: DnsCheckState = dhcpManagedManually
    ? 'success'
    : data.dhcp_config_status
      ? 'success'
      : 'error';
  const dhcpItemKey = dhcpManagedManually
    ? _('DHCP is managed manually')
    : _('DHCP has DNS server');

  const { state: effectiveState, description: effectiveDescription } =
    applyDnsPathPresentation(data, state, description);

  return {
    state: effectiveState,
    description: effectiveDescription,
    dhcpItemState,
    dhcpItemKey,
  };
}
