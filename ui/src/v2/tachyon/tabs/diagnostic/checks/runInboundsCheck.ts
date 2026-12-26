// @ts-nocheck
/* eslint-disable */
import { DIAGNOSTICS_CHECKS_MAP } from './constants';
import { TachyonShellMethods } from '../../../methods';
import { updateCheckStore } from './updateCheckStore';
import { getMeta } from '../helpers/getMeta';
import { tr } from '../../../helpers/i18n';
import { IDiagnosticsChecksItem } from '../../../services';
import { Tachyon } from '../../../types';
import { formatHostForUri } from '../../../../validators/hostPort';

function serverPrefix(item: Tachyon.InboundCheckItem) {
  return `${item.label}:`;
}

function formatListen(item: Tachyon.InboundCheckItem) {
  return `${formatHostForUri(item.listen)}:${Number(item.listen_port || 0)} [${item.required_proto}]`;
}

function getPortConflictItem(
  item: Tachyon.InboundCheckItem,
): IDiagnosticsChecksItem {
  const key = `${serverPrefix(item)} ${_('Port conflict')}`;

  if (item.port_conflict === 1) {
    return {
      state: 'error',
      key,
      value: `${_('Used by')}: ${item.port_conflict_owners || _('unknown')}`,
    };
  }

  return {
    state: 'success',
    key,
    value: _('No conflict detected'),
  };
}

function isRouterLocalPublicHost(
  item: Tachyon.InboundCheckItem,
  wanIp: string,
  lanIp?: string,
) {
  if (item.public_host_local === 1) {
    return true;
  }
  if (item.public_host_local === 0) {
    return false;
  }
  const host = String(item.public_host || '').trim();
  if (!host) {
    return false;
  }
  return Boolean((wanIp && host === wanIp) || (lanIp && host === lanIp));
}

function getPublicHostItem(
  item: Tachyon.InboundCheckItem,
  wanIp: string,
  lanIp?: string,
): IDiagnosticsChecksItem {
  const key = `${serverPrefix(item)} ${_('Public host')}`;
  const effectivePort = Number(
    item.effective_public_port || item.public_port || item.listen_port || 0,
  );
  const hostDisplay =
    item.public_host &&
    (item.behind_reverse_proxy === 1 ||
      (item.public_port &&
        item.public_port > 0 &&
        item.public_port !== item.listen_port)) &&
    effectivePort > 0
      ? `${item.public_host}:${effectivePort}`
      : item.public_host;

  if (!item.public_host) {
    return {
      state: 'warning',
      key,
      value: _('Not configured'),
    };
  }

  if (item.public_host_resolved === 0) {
    return {
      state: 'warning',
      key,
      value: `${hostDisplay} (${_('Does not resolve')})`,
    };
  }

  if (item.public_host_public === 0) {
    if (isRouterLocalPublicHost(item, wanIp, lanIp)) {
      return {
        state: 'info',
        key,
        value: `${hostDisplay} (${tr('локальный / за NAT', 'local / behind NAT')})`,
      };
    }

    return {
      state: 'warning',
      key,
      value: `${hostDisplay} (${_('Not public')})`,
    };
  }

  if (item.public_host_matches_wan === 0) {
    return {
      state: 'warning',
      key,
      value: `${item.public_host_ips || hostDisplay} / ${_('WAN')}: ${wanIp || _('Not detected')}`,
    };
  }

  return {
    state: 'success',
    key,
    value: hostDisplay,
  };
}

function getServerItems(
  item: Tachyon.InboundCheckItem,
  wanIp: string,
  lanIp?: string,
): IDiagnosticsChecksItem[] {
  const prefix = serverPrefix(item);
  const items: IDiagnosticsChecksItem[] = [
    {
      state: item.runtime_ok ? 'success' : 'error',
      key: `${prefix} ${_('Generated inbound')}`,
      value: `${item.tag} [${item.protocol}]`,
    },
  ];

  if (item.protocol === 'tailscale') {
    items.push(
      {
        state: 'success',
        key: `${prefix} ${_('Tailscale endpoint')}`,
        value: _('No public firewall port required'),
      },
      {
        state: item.routes_configured ? 'success' : 'warning',
        key: `${prefix} ${_('Routing rules')}`,
        value: item.routing_mode,
      },
    );

    return items;
  }

  if (item.protocol === 'json_inbound') {
    items.push({
      state: item.routes_configured ? 'success' : 'warning',
      key: `${prefix} ${_('Routing rules')}`,
      value: item.routing_mode,
    });

    return items;
  }

  const proxyPort = Number(item.effective_public_port || item.public_port || 0);
  const isReverseProxy = item.firewall_skip_reason === 'reverse_proxy';

  items.push(
    {
      state:
        item.listening === 1 && item.port_conflict !== 1 ? 'success' : 'error',
      key: `${prefix} ${_('Listening port')}`,
      value: formatListen(item),
    },
    getPortConflictItem(item),
    {
      state:
        item.firewall_open === 1
          ? 'success'
          : item.firewall_required === 0
            ? 'info'
            : item.firewall_open === -1
              ? 'warning'
              : 'error',
      key: `${prefix} ${_('Firewall WAN port')}`,
      value: isReverseProxy
        ? item.firewall_open === 1
          ? item.firewall_dnat ||
            (proxyPort > 0
              ? `${_('Reverse proxy mode')}: ${item.required_proto}/${proxyPort}`
              : _('Reverse proxy mode'))
          : proxyPort > 0
            ? `${_('Reverse proxy mode')} (${_('external port')}: ${proxyPort}, ${_('internal port closed on WAN')})`
            : `${_('Reverse proxy mode')} (${_('internal port closed on WAN')})`
        : item.firewall_open === 1
          ? item.firewall_dnat ||
            `${item.required_proto}/${Number(item.listen_port || 0)}`
          : item.firewall_required === 0
            ? item.firewall_skip_reason === 'auto_open_disabled'
              ? _('Skipped: auto-open in firewall is disabled')
              : _('Not required for this listen address')
            : item.firewall_open === -1
              ? _('Firewall status unavailable')
              : `${item.required_proto}/${Number(item.listen_port || 0)}`,
    },
    {
      state: item.routes_configured ? 'success' : 'warning',
      key: `${prefix} ${_('Routing rules')}`,
      value: item.routing_mode,
    },
    getPublicHostItem(item, wanIp, lanIp),
  );

  return items;
}

export async function runInboundsCheck() {
  const { order, title, code } = DIAGNOSTICS_CHECKS_MAP.INBOUNDS;

  updateCheckStore({
    order,
    code,
    title,
    description: _('Checking, please wait'),
    state: 'loading',
    items: [],
  });

  const inboundsChecks = await TachyonShellMethods.checkInbounds();

  if (!inboundsChecks.success) {
    updateCheckStore({
      order,
      code,
      title,
      description: _('Cannot receive checks result'),
      state: 'error',
      items: [],
    });

    throw new Error('Inbounds checks failed');
  }

  const data = inboundsChecks.data;

  if (!data.enabled_count) {
    updateCheckStore({
      order,
      code,
      title,
      description: _('No enabled server inbounds configured'),
      state: 'skipped',
      items: [],
    });

    return;
  }

  const requiresPublicWan =
    data.requires_public_wan !== undefined
      ? Boolean(data.requires_public_wan)
      : data.items.some(
          (item) =>
            item.protocol !== 'tailscale' && item.protocol !== 'json_inbound',
        );

  const extraWanV6 =
    data.wan_ipv6 && (!data.wan_ip || !data.wan_ip.includes(data.wan_ipv6))
      ? data.wan_ipv6
      : '';
  const wanDisplay = [data.wan_ip, extraWanV6].filter(Boolean).join(' · ');
  let wanState: IDiagnosticsChecksItem['state'] = 'warning';
  let wanValue = wanDisplay || _('Not detected');

  if (data.wan_public || data.wan_ipv6_public) {
    wanState = 'success';
  } else if (!requiresPublicWan) {
    wanState = 'success';
    const isOnlyTailscale = data.items.every(
      (item) => item.protocol === 'tailscale',
    );
    const note = isOnlyTailscale
      ? _('Tailscale does not require public WAN')
      : _('Public IP not required for this configuration');
    wanValue = wanDisplay ? `${wanDisplay} (${note})` : note;
  } else {
    const publicBoundItems = data.items.filter(
      (item) =>
        item.protocol !== 'tailscale' && item.protocol !== 'json_inbound',
    );
    const allHaveAcceptableHost =
      publicBoundItems.length > 0 &&
      publicBoundItems.every(
        (item) =>
          Boolean(item.public_host) &&
          item.public_host_resolved !== 0 &&
          ((item.public_host_public === 1 &&
            item.public_host_matches_wan !== 0) ||
            (item.public_host_public === 0 &&
              isRouterLocalPublicHost(item, data.wan_ip, data.lan_ip))),
      );

    if (allHaveAcceptableHost) {
      wanState = 'info';
      const extIp =
        data.external_ip && data.external_ip !== data.wan_ip
          ? data.external_ip
          : '';
      const natNote = tr('за NAT провайдера', 'behind ISP NAT');
      wanValue = extIp
        ? `${wanDisplay || data.wan_ip} -> ${extIp} (${natNote})`
        : wanDisplay
          ? `${wanDisplay} (${natNote})`
          : natNote;
    }
  }

  const items: IDiagnosticsChecksItem[] = [
    {
      state: wanState,
      key: _('WAN public IP'),
      value: wanValue,
    },
  ];

  data.items.forEach((item) => {
    items.push(...getServerItems(item, data.wan_ip, data.lan_ip));
  });

  const allGood = items.every(
    (item) => item.state === 'success' || item.state === 'info',
  );
  const atLeastOneGood = items.some((item) => item.state !== 'error');
  const { state, description } = getMeta({ atLeastOneGood, allGood });

  updateCheckStore({
    order,
    code,
    title,
    description,
    state,
    quickFix:
      state === 'error' || state === 'warning'
        ? {
            id: 'restart_core',
            label: tr('Перезапустить ядро', 'Restart core'),
            riskTier: 'disruptive',
          }
        : undefined,
    items,
  });

  if (!atLeastOneGood) {
    throw new Error('Inbounds checks failed');
  }
}
