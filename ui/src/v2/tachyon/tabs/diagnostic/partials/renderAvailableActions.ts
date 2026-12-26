// @ts-nocheck
/* eslint-disable */
import { renderButton } from '../../../../partials';
import {
  renderCircleCheckBigIcon24,
  renderCirclePlayIcon24,
  renderCircleStopIcon24,
  renderCogIcon24,
  renderPauseIcon24,
  renderPlayIcon24,
  renderRotateCcwIcon24,
  renderSquareChartGanttIcon24,
  renderDownloadIcon24,
  renderZapIcon,
  renderGlobeIcon,
  renderBotIcon,
  renderWrenchIcon,
} from '../../../../icons';
import { insertIf } from '../../../../helpers';

interface ActionProps {
  loading: boolean;
  visible: boolean;
  disabled: boolean;
  onClick: () => void;
  text?: string;
}

interface IRenderAvailableActionsProps {
  restart: ActionProps;
  start: ActionProps;
  stop: ActionProps;
  enable: ActionProps;
  disable: ActionProps;
  globalCheck: ActionProps;
  doctor: ActionProps;
  aiDoctor: ActionProps;
  aiChat?: ActionProps;
  strategyFuzzer?: ActionProps;
  restoreNativeInternet?: ActionProps;
  viewLogs: ActionProps;
  showTachyonCoreConfig: ActionProps;
  generateBugReport: ActionProps;
  checkServices: ActionProps;
  testLeaks?: ActionProps;
  routeExplain?: ActionProps;
  addressesHealth?: ActionProps;
  stabilityReport?: ActionProps;
  speedtest?: ActionProps;
  mtuScan?: ActionProps;
  probeTls?: ActionProps;
  prometheusMetrics?: ActionProps;
}

function renderActionBentoGroup(
  title: string | (string | Node)[],
  tagCode: string,
  buttons: HTMLElement[],
) {
  if (!buttons.length) {
    return null;
  }
  return E('section', { class: 'tachyon_diagnostic-action-group' }, [
    E('header', { class: 'tachyon_diagnostic-action-group__header' }, [
      E('b', { class: 'tachyon_diagnostic-action-group__title' }, title),
      E(
        'span',
        { class: 'tachyon_diagnostic-action-group__subtitle' },
        tagCode,
      ),
    ]),
    E('div', { class: 'tachyon_diagnostic-action-group__grid' }, buttons),
  ]);
}

export function renderAvailableActions({
  restart,
  start,
  stop,
  enable,
  disable,
  globalCheck,
  doctor,
  aiDoctor,
  aiChat,
  strategyFuzzer,
  restoreNativeInternet,
  viewLogs,
  showTachyonCoreConfig,
  generateBugReport,
  checkServices,
  testLeaks,
  routeExplain,
  addressesHealth,
  stabilityReport,
  speedtest,
  mtuScan,
  probeTls,
  prometheusMetrics,
}: IRenderAvailableActionsProps) {
  // 1. Service Control Group
  const serviceButtons: HTMLElement[] = [
    ...insertIf(restart.visible, [
      renderButton({
        classNames: ['cbi-button-apply'],
        onClick: restart.onClick,
        icon: renderRotateCcwIcon24,
        text: _('Restart Tachyon'),
        loading: restart.loading,
        disabled: restart.disabled,
      }),
    ]),
    ...insertIf(stop.visible, [
      renderButton({
        classNames: ['cbi-button-remove'],
        onClick: stop.onClick,
        icon: renderCircleStopIcon24,
        text: _('Stop Tachyon'),
        loading: stop.loading,
        disabled: stop.disabled,
      }),
    ]),
    ...insertIf(start.visible, [
      renderButton({
        classNames: ['cbi-button-save'],
        onClick: start.onClick,
        icon: renderCirclePlayIcon24,
        text: _('Start Tachyon'),
        loading: start.loading,
        disabled: start.disabled,
      }),
    ]),
    ...insertIf(disable.visible, [
      renderButton({
        classNames: ['cbi-button-remove'],
        onClick: disable.onClick,
        icon: renderPauseIcon24,
        text: _('Disable autostart'),
        loading: disable.loading,
        disabled: disable.disabled,
      }),
    ]),
    ...insertIf(enable.visible, [
      renderButton({
        classNames: ['cbi-button-save'],
        onClick: enable.onClick,
        icon: renderPlayIcon24,
        text: _('Enable autostart'),
        loading: enable.loading,
        disabled: enable.disabled,
      }),
    ]),
    ...insertIf(!!restoreNativeInternet?.visible, [
      renderButton({
        classNames: ['cbi-button-reset'],
        onClick: restoreNativeInternet!.onClick,
        icon: renderCircleStopIcon24,
        text: _('Restore Native Internet'),
        loading: restoreNativeInternet!.loading,
        disabled: restoreNativeInternet!.disabled,
      }),
    ]),
  ];

  // 2. Network & Route Verification Group
  const networkButtons: HTMLElement[] = [
    ...insertIf(checkServices.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: checkServices.onClick,
        icon: renderSquareChartGanttIcon24,
        text: _('Check Services'),
        loading: checkServices.loading,
        disabled: checkServices.disabled,
      }),
    ]),
    ...insertIf(!!testLeaks?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: testLeaks!.onClick,
        icon: renderCircleCheckBigIcon24,
        text: _('IP & DNS Leak Test'),
        loading: testLeaks!.loading,
        disabled: testLeaks!.disabled,
      }),
    ]),
    ...insertIf(!!routeExplain?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: routeExplain!.onClick,
        icon: renderSquareChartGanttIcon24,
        text: _('Route Decision Explainer'),
        loading: routeExplain!.loading,
        disabled: routeExplain!.disabled,
      }),
    ]),
    ...insertIf(!!addressesHealth?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: addressesHealth!.onClick,
        icon: renderGlobeIcon,
        text: _('Addresses (Address Health)'),
        loading: addressesHealth!.loading,
        disabled: addressesHealth!.disabled,
      }),
    ]),
    ...insertIf(!!stabilityReport?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: stabilityReport!.onClick,
        icon: renderCircleCheckBigIcon24,
        text: _('Stability & Fleet Report'),
        loading: stabilityReport!.loading,
        disabled: stabilityReport!.disabled,
      }),
    ]),
    ...insertIf(!!speedtest?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: speedtest!.onClick,
        icon: renderZapIcon,
        text: speedtest!.text || 'Speedtest (10–100 MB)',
        loading: speedtest!.loading,
        disabled: speedtest!.disabled,
      }),
    ]),
    ...insertIf(!!mtuScan?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: mtuScan!.onClick,
        icon: renderGlobeIcon,
        text: mtuScan!.text || 'MtuAutoScan (1460..1280)',
        loading: mtuScan!.loading,
        disabled: mtuScan!.disabled,
      }),
    ]),
    ...insertIf(!!probeTls?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: probeTls!.onClick,
        icon: renderGlobeIcon,
        text: probeTls!.text || _('TLS / Donor Probe (probe-tls)'),
        loading: probeTls!.loading,
        disabled: probeTls!.disabled,
      }),
    ]),
  ];

  // 3. AI & Automated Repair Group
  const aiAndRepairButtons: HTMLElement[] = [
    ...insertIf(aiDoctor.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: aiDoctor.onClick,
        icon: renderRotateCcwIcon24,
        text: _('Run AI Doctor'),
        loading: aiDoctor.loading,
        disabled: aiDoctor.disabled,
      }),
    ]),
    ...insertIf(!!aiChat?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: aiChat!.onClick,
        icon: renderCircleCheckBigIcon24,
        text: _('AI Chat Assistant'),
        loading: aiChat!.loading,
        disabled: aiChat!.disabled,
      }),
    ]),
    ...insertIf(doctor.visible, [
      renderButton({
        onClick: doctor.onClick,
        icon: renderRotateCcwIcon24,
        text: _('Run doctor repair'),
        loading: doctor.loading,
        disabled: doctor.disabled,
      }),
    ]),
    ...insertIf(!!strategyFuzzer?.visible, [
      renderButton({
        classNames: ['cbi-button-action'],
        onClick: strategyFuzzer!.onClick,
        icon: renderCirclePlayIcon24,
        text: _('Desync Strategy Fuzzer'),
        loading: strategyFuzzer!.loading,
        disabled: strategyFuzzer!.disabled,
      }),
    ]),
  ];

  // 4. Logs, Config & Reports Group
  const debugButtons: HTMLElement[] = [
    ...insertIf(viewLogs.visible, [
      renderButton({
        onClick: viewLogs.onClick,
        icon: renderSquareChartGanttIcon24,
        text: _('View logs'),
        loading: viewLogs.loading,
        disabled: viewLogs.disabled,
      }),
    ]),
    ...insertIf(showTachyonCoreConfig.visible, [
      renderButton({
        onClick: showTachyonCoreConfig.onClick,
        icon: renderCogIcon24,
        text: showTachyonCoreConfig.text || _('Show Tachyon Core config'),
        loading: showTachyonCoreConfig.loading,
        disabled: showTachyonCoreConfig.disabled,
      }),
    ]),
    ...insertIf(globalCheck.visible, [
      renderButton({
        onClick: globalCheck.onClick,
        icon: renderCircleCheckBigIcon24,
        text: _('Get global check'),
        loading: globalCheck.loading,
        disabled: globalCheck.disabled,
      }),
    ]),
    ...insertIf(generateBugReport.visible, [
      renderButton({
        onClick: generateBugReport.onClick,
        icon: renderDownloadIcon24,
        text: _('Generate bug report'),
        loading: generateBugReport.loading,
        disabled: generateBugReport.disabled,
      }),
    ]),
    ...insertIf(!!prometheusMetrics?.visible, [
      renderButton({
        onClick: prometheusMetrics!.onClick,
        icon: renderSquareChartGanttIcon24,
        text: prometheusMetrics!.text || _('Prometheus Metrics (/metrics)'),
        loading: prometheusMetrics!.loading,
        disabled: prometheusMetrics!.disabled,
      }),
    ]),
  ];

  const groups = [
    renderActionBentoGroup(
      [renderZapIcon(13), _('Service Control')],
      'DAEMON · INIT',
      serviceButtons,
    ),
    renderActionBentoGroup(
      [renderGlobeIcon(13), _('Network & Route Verification')],
      'PROBES · TRACE',
      networkButtons,
    ),
    renderActionBentoGroup(
      [renderBotIcon(13), _('Automated Diagnostics & Desync')],
      'DOCTOR · FUZZER',
      aiAndRepairButtons,
    ),
    renderActionBentoGroup(
      [renderWrenchIcon(13), _('Logs, Config & Reports')],
      'CONFIG · EXPORT',
      debugButtons,
    ),
  ].filter(Boolean) as HTMLElement[];

  return E(
    'div',
    { class: 'tachyon_diagnostic-page__right-bar__actions' },
    groups,
  );
}
