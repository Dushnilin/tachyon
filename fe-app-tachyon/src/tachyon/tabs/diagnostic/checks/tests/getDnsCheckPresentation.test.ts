import { beforeEach, describe, expect, it } from 'vitest';
import {
  FULL_EDITION_CAPABILITIES,
  LIGHT_EDITION_CAPABILITIES,
} from '../../../../helpers/edition';
import { store } from '../../../../services/store.service';
import { getDnsCheckPresentation } from '../getDnsCheckPresentation';

const baseDnsResult = {
  dns_type: 'udp' as const,
  dns_server: '77.88.8.8',
  dns_server_index: 0,
  dns_server_count: 1,
  dns_status: 1 as const,
  dns_on_router: 1 as const,
  bootstrap_dns_server: '77.88.8.8',
  bootstrap_dns_server_index: 0,
  bootstrap_dns_server_count: 1,
  bootstrap_dns_status: 1 as const,
  dhcp_config_status: 0 as const,
  dont_touch_dhcp: 0 as const,
};

describe('getDnsCheckPresentation', () => {
  beforeEach(() => {
    store.set({
      diagnosticsSystemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'full',
        edition_capabilities: { ...FULL_EDITION_CAPABILITIES },
      },
    });
  });

  it('shows manual DHCP mode as informational success when everything else passes', () => {
    expect(
      getDnsCheckPresentation({
        ...baseDnsResult,
        dont_touch_dhcp: 1,
      }),
    ).toMatchObject({
      state: 'success',
      description: 'Checks passed with manual DHCP',
      dhcpItemState: 'success',
      dhcpItemKey: 'DHCP is managed manually',
    });
  });

  it('keeps a mismatched managed DHCP config as an error item', () => {
    expect(getDnsCheckPresentation(baseDnsResult)).toMatchObject({
      state: 'warning',
      description: 'Issues detected',
      dhcpItemState: 'error',
      dhcpItemKey: 'DHCP has DNS server',
    });
  });

  it('flags SERVFAIL / FakeIP collision / unresolved truncated in Full edition', () => {
    expect(
      getDnsCheckPresentation({
        ...baseDnsResult,
        dhcp_config_status: 1,
        dns_path_classification: 'servfail',
        fakeip_collision: true,
      }),
    ).toMatchObject({
      state: 'warning',
      description: 'Checks passed (servfail)',
    });

    expect(
      getDnsCheckPresentation({
        ...baseDnsResult,
        dhcp_config_status: 1,
        dns_path_classification: 'truncated',
        dns_path_tcp_fallback_ok: false,
      }),
    ).toMatchObject({
      state: 'warning',
      description: 'Checks passed (truncated)',
    });
  });

  it('ignores DNS Path Doctor extra fields in Light edition', () => {
    store.set({
      diagnosticsSystemInfo: {
        ...store.get().diagnosticsSystemInfo,
        tachyon_edition: 'light',
        edition_capabilities: { ...LIGHT_EDITION_CAPABILITIES },
      },
    });
    expect(
      getDnsCheckPresentation({
        ...baseDnsResult,
        dhcp_config_status: 1,
        dns_path_classification: 'servfail',
        fakeip_collision: true,
      }),
    ).toMatchObject({
      state: 'success',
      description: 'Checks passed',
    });
  });
});
