import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { confirmDialog } from '../../../components/ConfirmDialog';
import {
  IconActivity,
  IconDownload,
  IconExternalLink,
  IconGlobe,
  IconPlay,
  IconRefresh,
  IconRoute,
  IconShield,
  /* @tachyon-full-only:start */
  IconSparkles,
  /* @tachyon-full-only:end */
  IconSquare,
  IconTerminal,
  IconWrench,
  IconZap,
} from '../../../components/Icons';
import { tr } from '../../../i18n';
import { appStore, refreshStatus, useAppSelector } from '../../../store/appStore';
/* @tachyon-full-only:start */
import { isFullFeatureAvailable } from '../../../store/appStore';
/* @tachyon-full-only:end */
import { showToast } from '../../../store/toastStore';
import { asBool, downloadBugReportYaml, extractErrorMessage } from '../helpers';

export interface OperationsDockProps {
  onOpenDnsBenchmark: () => void;
  onOpenLeakCheck: () => void;
  onOpenMtuScan: () => void;
  onOpenSpeedtest: () => void;
  onOpenStability: () => void;
  onOpenTlsProbe: () => void;
  onOpenRouteExplain: () => void;
  onOpenServiceCheck: () => void;
  onOpenAddresses: () => void;
  onOpenDoctorReport: () => void;
  onOpenViewLogs: () => void;
  onOpenCoreConfig: () => void;
  onOpenGlobalCheck: () => void;
  onOpenPrometheusMetrics: () => void;
  onOpenSupport: () => void;
  onOpenSupportBundle: () => void;
  /* @tachyon-full-only:start */
  onOpenAiDoctor?: () => void;
  onOpenAiChat?: () => void;
  onOpenFuzzer?: () => void;
  /* @tachyon-full-only:end */
}

export function OperationsDock(props: OperationsDockProps) {
  const system = useAppSelector((s) => s.bootstrap?.system);
  const status = useAppSelector((s) => s.status);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [autostartOverride, setAutostartOverride] = useState<boolean | null>(null);
  /* @tachyon-full-only:start */
  const canAiDoctor = isFullFeatureAvailable('ai_doctor');
  const canFuzzer = isFullFeatureAvailable('fuzzer');
  /* @tachyon-full-only:end */

  const coreRunning = asBool(status?.running ?? status?.core_running, false);
  const autostartEnabled = autostartOverride ?? asBool(system?.autostart_enabled ?? status?.autostart_enabled, true);

  const runCoreAction = async (action: 'start' | 'stop' | 'restart') => {
    setBusyAction(action);
    try {
      if (action === 'start') await endpoints.core.start();
      if (action === 'stop') await endpoints.core.stop();
      if (action === 'restart') await endpoints.core.restart();
      await refreshStatus();
      showToast(
        action === 'start' ? tr('Ядро запущено', 'Core started') : action === 'stop' ? tr('Ядро остановлено', 'Core stopped') : tr('Ядро перезапущено', 'Core restarted'),
        'success',
      );
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка управления ядром', 'Core action failed')), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleToggleAutostart = async (next: boolean) => {
    setBusyAction('autostart');
    try {
      await endpoints.core.setAutostart(next);
      setAutostartOverride(next);
      showToast(next ? tr('Автозапуск включён', 'Autostart enabled') : tr('Автозапуск выключен', 'Autostart disabled'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка изменения автозапуска', 'Failed to toggle autostart')), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleRestoreNativeInternet = async () => {
    const ok = await confirmDialog({
      title: tr('Вернуть прямой интернет', 'Restore Native Internet'),
      message: tr('Служба Tachyon Core будет остановлена, маршрутизация вернётся к стандартной сети провайдера. Продолжить?', 'Tachyon Core will be stopped and traffic will return to direct ISP routing. Continue?'),
      confirmLabel: tr('Остановить и вернуть', 'Stop & Restore'),
      danger: true,
    });
    if (!ok) return;
    await runCoreAction('stop');
  };

  const handleBugReport = async () => {
    setBusyAction('bugreport');
    try {
      await downloadBugReportYaml();
      showToast(tr('YAML баг-репорт скачан', 'YAML bug report downloaded'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось сформировать баг-репорт', 'Failed to generate bug report')), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div class="tachyon-ops-dock">
      <section class="tachyon_diagnostic-action-group ty-stack" style={{ gap: '10px' }}>
        <header style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12.5px' }}>
            <IconZap size={13} />
            {tr('Управление сервисом', 'Service Control')}
          </b>
          <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>DAEMON · INIT</span>
        </header>
        <div class="tachyon_diagnostic-action-group__grid">
          <button type="button" class="btn btn-primary btn-sm" disabled={busyAction !== null} onClick={() => void runCoreAction('restart')}>
            <IconRefresh size={12} />
            {tr('Перезапустить', 'Restart')}
          </button>
          {coreRunning ? (
            <button type="button" class="btn btn-sm" disabled={busyAction !== null} onClick={() => void runCoreAction('stop')}>
              <IconSquare size={12} />
              {tr('Остановить', 'Stop')}
            </button>
          ) : (
            <button type="button" class="btn btn-sm" disabled={busyAction !== null} onClick={() => void runCoreAction('start')}>
              <IconPlay size={12} />
              {tr('Запустить', 'Start')}
            </button>
          )}
          <button type="button" class="btn btn-sm" disabled={busyAction !== null} onClick={() => void handleToggleAutostart(!autostartEnabled)}>
            {autostartEnabled ? tr('Отключить автозапуск', 'Disable autostart') : tr('Включить автозапуск', 'Enable autostart')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busyAction !== null} onClick={() => void handleRestoreNativeInternet()}>
            {tr('Вернуть прямой интернет', 'Restore Native Internet')}
          </button>
        </div>
      </section>

      <section class="tachyon_diagnostic-action-group ty-stack" style={{ gap: '10px' }}>
        <header style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12.5px' }}>
            <IconGlobe size={13} />
            {tr('Проверка сети и маршрутов', 'Network & Route Verification')}
          </b>
          <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>PROBES · TRACE</span>
        </header>
        <div class="tachyon_diagnostic-action-group__grid">
          <button type="button" class="btn btn-sm" onClick={props.onOpenServiceCheck}><IconActivity size={13} />{tr('Проверка сервисов', 'Service Check')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenLeakCheck}><IconShield size={13} />{tr('Проверка утечек IP/DNS', 'Leak Check')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenRouteExplain}><IconRoute size={13} />{tr('Трассировка маршрута', 'Route Explain')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenAddresses}><IconGlobe size={13} />{tr('Адреса (Address Health)', 'Addresses')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenDnsBenchmark}><IconGlobe size={13} />{tr('Бенчмарк DNS', 'DNS Benchmark')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenTlsProbe}><IconShield size={13} />{tr('TLS / Donor Probe', 'TLS / Donor Probe')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenMtuScan}><IconZap size={13} />{tr('Автоподбор MTU', 'MTU Scan')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenSpeedtest}><IconActivity size={13} />{tr('Замер скорости', 'Speedtest')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenStability}><IconShield size={13} />{tr('Стабильность и серверы', 'Stability & Fleet')}</button>
        </div>
      </section>

      <section class="tachyon_diagnostic-action-group ty-stack" style={{ gap: '10px' }}>
        <header style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12.5px' }}>
            <IconWrench size={13} />
            {tr('Автоматическая диагностика', 'Automated Diagnostics')}
          </b>
          <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>DOCTOR</span>
        </header>
        <div class="tachyon_diagnostic-action-group__grid">
          {/* @tachyon-full-only:start */}
          {canAiDoctor && props.onOpenAiDoctor && (
            <button type="button" class="btn btn-primary btn-sm" onClick={props.onOpenAiDoctor}><IconSparkles size={13} />AI Doctor</button>
          )}
          {canAiDoctor && props.onOpenAiChat && (
            <button type="button" class="btn btn-sm" onClick={props.onOpenAiChat}><IconSparkles size={13} />{tr('AI Чат', 'AI Chat')}</button>
          )}
          {canFuzzer && props.onOpenFuzzer && (
            <button type="button" class="btn btn-sm" onClick={props.onOpenFuzzer}><IconWrench size={13} />{tr('Подбор стратегии', 'Strategy Fuzzer')}</button>
          )}
          {/* @tachyon-full-only:end */}
          <button type="button" class="btn btn-sm" onClick={props.onOpenDoctorReport}><IconWrench size={13} />{tr('Отчёт и ремонт Doctor', 'Doctor Repair')}</button>
        </div>
      </section>

      <section class="tachyon_diagnostic-action-group ty-stack" style={{ gap: '10px' }}>
        <header style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12.5px' }}>
            <IconTerminal size={13} />
            {tr('Логи, конфиг и отчёты', 'Logs, Config & Reports')}
          </b>
          <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>CONFIG · EXPORT</span>
        </header>
        <div class="tachyon_diagnostic-action-group__grid">
          <button type="button" class="btn btn-sm" onClick={props.onOpenViewLogs}><IconTerminal size={12} />{tr('Просмотр логов', 'View Logs')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenCoreConfig}>{tr('Конфиг ядра', 'Show Core Config')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenGlobalCheck}>{tr('Global Check', 'Global Check')}</button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenPrometheusMetrics}>{tr('Метрики Prometheus', 'Prometheus Metrics')}</button>
          <button type="button" class="btn btn-sm" disabled={busyAction === 'bugreport'} onClick={() => void handleBugReport()}>
            <IconDownload size={12} />
            {busyAction === 'bugreport' ? tr('Сборка YAML...', 'Generating...') : tr('Баг-репорт YAML', 'Bug Report')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenSupportBundle}>{tr('Пакет поддержки / Blackbox', 'Support Bundle / Blackbox')}</button>
          <button type="button" class="btn btn-sm" onClick={() => appStore.setState({ activeNav: 'monitoring' })}>
            <IconActivity size={12} />
            {tr('Открыть мониторинг', 'Open Monitoring')}
          </button>
        </div>
      </section>

      <section class="tachyon_diagnostic-wiki-card">
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
          <b style={{ fontSize: '12.5px' }}>{tr('Документация и ресурсы проекта', 'Documentation & Project Links')}</b>
          <span class="ty-muted" style={{ fontSize: '10.5px', fontFamily: 'var(--mono)' }}>DOCS · REPO</span>
        </div>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
          <button type="button" class="btn btn-sm" onClick={() => window.open('https://github.com/Dushnilin/tachyon#readme', '_blank', 'noopener,noreferrer')}>
            <IconExternalLink size={12} />
            {tr('Страница проекта', 'Open Project Page')}
          </button>
          <button type="button" class="btn btn-sm" onClick={() => window.open('https://t.me/tachyon_proxy', '_blank', 'noopener,noreferrer')}>
            <IconExternalLink size={12} />
            {tr('Telegram-канал', 'Telegram Channel')}
          </button>
          <button type="button" class="btn btn-primary btn-sm" onClick={props.onOpenSupport}>
            {tr('Поддержать разработку', 'Support Development')}
          </button>
        </div>
      </section>
    </div>
  );
}
