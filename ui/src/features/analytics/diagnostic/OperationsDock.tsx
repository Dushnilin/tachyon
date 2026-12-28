import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { confirmDialog } from '../../../components/ConfirmDialog';
import {
  IconActivity,
  IconBookOpen,
  IconBot,
  IconCheck,
  IconDownload,
  IconGlobe,
  IconHeart,
  IconList,
  IconPlay,
  IconRefresh,
  IconSend,
  IconSettings,
  IconSquare,
  IconWrench,
  IconZap,
} from '../../../components/Icons';
import { tr } from '../../../i18n';
import { refreshStatus, useAppSelector } from '../../../store/appStore';
/* @tachyon-full-only:start */
import { isFullFeatureAvailable } from '../../../store/appStore';
/* @tachyon-full-only:end */
import { showToast } from '../../../store/toastStore';
import { asBool, downloadBugReportYaml, extractErrorMessage } from '../helpers';

export interface OperationsDockProps {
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

  let automationMeta = 'DOCTOR';
  /* @tachyon-full-only:start */
  if (canFuzzer && props.onOpenFuzzer) automationMeta = 'DOCTOR · FUZZER';
  /* @tachyon-full-only:end */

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
      showToast(extractErrorMessage(err, tr('Действие сервиса не выполнено', 'Service action failed')), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleToggleAutostart = async (next: boolean) => {
    setBusyAction('autostart');
    try {
      await endpoints.core.setAutostart(next);
      setAutostartOverride(next);
      showToast(next ? tr('Автостарт включён', 'Autostart enabled') : tr('Автостарт отключён', 'Autostart disabled'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Действие сервиса не выполнено', 'Service action failed')), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  const handleRestoreNativeInternet = async () => {
    const ok = await confirmDialog({
      title: tr('Вернуть обычный интернет', 'Restore Native Internet'),
      message: tr('Восстановление прямого интернета (остановка Tachyon)...', 'Restoring native direct internet (stopping Tachyon)...'),
      confirmLabel: tr('Вернуть обычный интернет', 'Restore Native Internet'),
      danger: true,
    });
    if (!ok) return;
    await runCoreAction('stop');
  };

  const handleBugReport = async () => {
    setBusyAction('bugreport');
    try {
      await downloadBugReportYaml();
      showToast(tr('Отчёт об ошибке загружен', 'Bug report downloaded'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось создать отчёт об ошибке', 'Failed to generate bug report')), 'error');
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div class="tachyon_diagnostic-page__right-bar">
      <div class="tachyon_diagnostic-page__right-bar__actions">
        <section class="tachyon_diagnostic-action-group">
          <header class="tachyon_diagnostic-action-group__header">
            <b class="tachyon_diagnostic-action-group__title">
              <IconZap size={13} />
              {tr('Управление службой', 'Service Control')}
            </b>
            <span class="tachyon_diagnostic-action-group__subtitle">DAEMON · INIT</span>
          </header>
          <div class="tachyon_diagnostic-action-group__grid">
            <button type="button" class="btn tachyon-diag-btn--action" disabled={busyAction !== null} onClick={() => void runCoreAction('restart')}>
              <IconRefresh size={13} />
              {tr('Перезапустить Tachyon', 'Restart Tachyon')}
            </button>
            {coreRunning ? (
              <button type="button" class="btn tachyon-diag-btn--danger" disabled={busyAction !== null} onClick={() => void runCoreAction('stop')}>
                <IconSquare size={13} />
                {tr('Остановить Tachyon', 'Stop Tachyon')}
              </button>
            ) : (
              <button type="button" class="btn tachyon-diag-btn--success" disabled={busyAction !== null} onClick={() => void runCoreAction('start')}>
                <IconPlay size={13} />
                {tr('Запустить Tachyon', 'Start Tachyon')}
              </button>
            )}
            <button
              type="button"
              class={`btn ${autostartEnabled ? 'tachyon-diag-btn--danger' : 'tachyon-diag-btn--success'}`}
              disabled={busyAction !== null}
              onClick={() => void handleToggleAutostart(!autostartEnabled)}
            >
              {autostartEnabled ? <IconSquare size={13} /> : <IconPlay size={13} />}
              {autostartEnabled ? tr('Отключить автостарт', 'Disable autostart') : tr('Включить автостарт', 'Enable autostart')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--danger" disabled={busyAction !== null} onClick={() => void handleRestoreNativeInternet()}>
              <IconSquare size={13} />
              {tr('Вернуть обычный интернет', 'Restore Native Internet')}
            </button>
          </div>
        </section>

        <section class="tachyon_diagnostic-action-group">
          <header class="tachyon_diagnostic-action-group__header">
            <b class="tachyon_diagnostic-action-group__title">
              <IconGlobe size={13} />
              {tr('Проверка сети и маршрутизации', 'Network & Route Verification')}
            </b>
            <span class="tachyon_diagnostic-action-group__subtitle">PROBES · TRACE</span>
          </header>
          <div class="tachyon_diagnostic-action-group__grid">
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenServiceCheck}>
              <IconList size={13} />
              {tr('Проверить сервисы', 'Check Services')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenLeakCheck}>
              <IconCheck size={13} />
              {tr('Проверка утечек IP и DNS', 'IP & DNS Leak Test')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenRouteExplain}>
              <IconList size={13} />
              {tr('Анализатор решений маршрутизации', 'Route Decision Explainer')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenAddresses}>
              <IconGlobe size={13} />
              {tr('Адреса (здоровье узлов)', 'Addresses (Address Health)')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenStability}>
              <IconCheck size={13} />
              {tr('Отчёт о стабильности', 'Stability & Fleet Report')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenSpeedtest}>
              <IconZap size={13} />
              {tr('Тест скорости (10–100 МБ)', 'Speedtest (10–100 MB)')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenMtuScan}>
              <IconGlobe size={13} />
              {tr('Автоподбор MTU (1460..1280)', 'MtuAutoScan (1460..1280)')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenTlsProbe}>
              <IconGlobe size={13} />
              {tr('TLS / донор-проба (probe-tls)', 'TLS / Donor Probe (probe-tls)')}
            </button>
          </div>
        </section>

        <section class="tachyon_diagnostic-action-group">
          <header class="tachyon_diagnostic-action-group__header">
            <b class="tachyon_diagnostic-action-group__title">
              <IconBot size={13} />
              {tr('Автоматика и десинхронизация', 'Automated Diagnostics & Desync')}
            </b>
            <span class="tachyon_diagnostic-action-group__subtitle">{automationMeta}</span>
          </header>
          <div class="tachyon_diagnostic-action-group__grid">
            {/* @tachyon-full-only:start */}
            {canAiDoctor && props.onOpenAiDoctor && (
              <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenAiDoctor}>
                <IconRefresh size={13} />
                {tr('Запустить ИИ-доктора', 'Run AI Doctor')}
              </button>
            )}
            {canAiDoctor && props.onOpenAiChat && (
              <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenAiChat}>
                <IconCheck size={13} />
                {tr('ИИ Чат-ассистент', 'AI Chat Assistant')}
              </button>
            )}
            {/* @tachyon-full-only:end */}
            <button type="button" class="btn tachyon-diag-btn--neutral" onClick={props.onOpenDoctorReport}>
              <IconRefresh size={13} />
              {tr('Запустить восстановление', 'Run doctor repair')}
            </button>
            {/* @tachyon-full-only:start */}
            {canFuzzer && props.onOpenFuzzer && (
              <button type="button" class="btn tachyon-diag-btn--action" onClick={props.onOpenFuzzer}>
                <IconPlay size={13} />
                {tr('Подбор профилей десинхронизации', 'Desync Strategy Fuzzer')}
              </button>
            )}
            {/* @tachyon-full-only:end */}
          </div>
        </section>

        <section class="tachyon_diagnostic-action-group">
          <header class="tachyon_diagnostic-action-group__header">
            <b class="tachyon_diagnostic-action-group__title">
              <IconWrench size={13} />
              {tr('Логи, конфигурация и отчёты', 'Logs, Config & Reports')}
            </b>
            <span class="tachyon_diagnostic-action-group__subtitle">CONFIG · EXPORT</span>
          </header>
          <div class="tachyon_diagnostic-action-group__grid">
            <button type="button" class="btn tachyon-diag-btn--neutral" onClick={props.onOpenViewLogs}>
              <IconList size={13} />
              {tr('Посмотреть логи', 'View logs')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--neutral" onClick={props.onOpenCoreConfig}>
              <IconSettings size={13} />
              {tr('Показать Tachyon Core конфигурацию', 'Show Tachyon Core config')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--neutral" onClick={props.onOpenGlobalCheck}>
              <IconCheck size={13} />
              {tr('Получить глобальную проверку', 'Get global check')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--neutral" disabled={busyAction === 'bugreport'} onClick={() => void handleBugReport()}>
              <IconDownload size={13} />
              {tr('Сгенерировать баг-репорт', 'Generate bug report')}
            </button>
            <button type="button" class="btn tachyon-diag-btn--neutral" onClick={props.onOpenPrometheusMetrics}>
              <IconActivity size={13} />
              {tr('Метрики Prometheus (/metrics)', 'Prometheus Metrics (/metrics)')}
            </button>
          </div>
        </section>
      </div>

      <section class="tachyon_diagnostic-page__right-bar__wiki">
        <header class="tachyon_diagnostic-page__right-bar__wiki__content">
          <div class="tachyon_diagnostic-page__right-bar__wiki__texts">
            <span class="tachyon_diagnostic-page__right-bar__wiki__icon"><IconBookOpen size={14} /></span>
            <b>{tr('Документация и ресурсы проекта', 'Documentation & Project Links')}</b>
          </div>
          <span class="tachyon_diagnostic-page__right-bar__wiki__meta">DOCS · REPO</span>
        </header>
        <button type="button" class="btn tachyon-diag-btn--neutral" onClick={() => window.open('https://github.com/Dushnilin/tachyon#readme', '_blank', 'noopener,noreferrer')}>
          {tr('Открыть страницу проекта', 'Open Project Page')}
        </button>
        <button type="button" class="btn tachyon-diag-btn--neutral" onClick={() => window.open('https://t.me/tachyon_proxy', '_blank', 'noopener,noreferrer')}>
          <IconSend size={13} />
          {tr('Telegram канал', 'Telegram Channel')}
        </button>
        <button type="button" class="btn tachyon-diag-btn--neutral" onClick={props.onOpenSupport}>
          <IconHeart size={13} />
          {tr('Поддержать разработку', 'Support Development')}
        </button>
      </section>
    </div>
  );
}
