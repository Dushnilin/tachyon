import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import {
  IconActivity,
  IconDownload,
  IconGlobe,
  IconPlay,
  IconRefresh,
  IconRoute,
  IconShield,
  /* @tachyon-full-only:start */
  IconSparkles,
  /* @tachyon-full-only:end */
  IconSquare,
  IconWrench,
  IconZap,
} from '../../../components/Icons';
import { tr } from '../../../i18n';
import { appStore, refreshStatus } from '../../../store/appStore';
/* @tachyon-full-only:start */
import { isFullFeatureAvailable } from '../../../store/appStore';
/* @tachyon-full-only:end */
import { showToast } from '../../../store/toastStore';
import { downloadBugReportYaml, extractErrorMessage } from '../helpers';

export interface OperationsDockProps {
  onOpenDnsBenchmark: () => void;
  onOpenLeakCheck: () => void;
  onOpenMtuScan: () => void;
  onOpenSpeedtest: () => void;
  onOpenStability: () => void;
  onOpenRouteExplain: () => void;
  onOpenServiceCheck: () => void;
  onOpenSupport: () => void;
  /* @tachyon-full-only:start */
  onOpenAiDoctor?: () => void;
  onOpenAiChat?: () => void;
  onOpenFuzzer?: () => void;
  /* @tachyon-full-only:end */
}

export function OperationsDock(props: OperationsDockProps) {
  const [busyAction, setBusyAction] = useState<string | null>(null);
  /* @tachyon-full-only:start */
  const canAiDoctor = isFullFeatureAvailable('ai_doctor');
  const canFuzzer = isFullFeatureAvailable('fuzzer');
  /* @tachyon-full-only:end */

  const runCoreAction = async (action: 'start' | 'stop' | 'restart') => {
    setBusyAction(action);
    try {
      if (action === 'start') await endpoints.core.start();
      if (action === 'stop') await endpoints.core.stop();
      if (action === 'restart') await endpoints.core.restart();
      await refreshStatus();
      showToast(
        action === 'start'
          ? tr('Ядро запущено', 'Core started')
          : action === 'stop'
            ? tr('Ядро остановлено', 'Core stopped')
            : tr('Ядро перезапущено', 'Core restarted'),
        'success',
      );
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Ошибка управления ядром', 'Core action failed')),
        'error',
      );
    } finally {
      setBusyAction(null);
    }
  };

  const handleBugReport = async () => {
    setBusyAction('bugreport');
    try {
      await downloadBugReportYaml();
      showToast(tr('YAML баг-репорт скачан', 'YAML bug report downloaded'), 'success');
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось сформировать баг-репорт', 'Failed to generate bug report')),
        'error',
      );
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
          <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>
            CORE
          </span>
        </header>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
          <button
            type="button"
            class="btn btn-primary btn-sm"
            disabled={busyAction !== null}
            onClick={() => void runCoreAction('restart')}
          >
            <IconRefresh size={12} />
            {tr('Перезапустить', 'Restart')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            disabled={busyAction !== null}
            onClick={() => void runCoreAction('start')}
          >
            <IconPlay size={12} />
            {tr('Запустить', 'Start')}
          </button>
          <button
            type="button"
            class="btn btn-danger btn-sm"
            disabled={busyAction !== null}
            onClick={() => void runCoreAction('stop')}
          >
            <IconSquare size={12} />
            {tr('Остановить', 'Stop')}
          </button>
        </div>
      </section>

      <section class="tachyon_diagnostic-action-group ty-stack" style={{ gap: '10px' }}>
        <header style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12.5px' }}>
            <IconGlobe size={13} />
            {tr('Проверка сети и маршрутов', 'Network & Route Verification')}
          </b>
          <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>
            PROBES
          </span>
        </header>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(175px, 1fr))', gap: '8px' }}>
          <button type="button" class="btn btn-sm" onClick={props.onOpenServiceCheck}>
            <IconActivity size={13} />
            {tr('Проверка сервисов', 'Service Check')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenLeakCheck}>
            <IconShield size={13} />
            {tr('Проверка утечек IP/DNS', 'IP & DNS Leak Test')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenRouteExplain}>
            <IconRoute size={13} />
            {tr('Трассировка маршрута', 'Route Explainer')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenDnsBenchmark}>
            <IconGlobe size={13} />
            {tr('Бенчмарк DNS', 'DNS Benchmark')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenMtuScan}>
            <IconZap size={13} />
            {tr('Автоподбор MTU', 'MTU Scan')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenSpeedtest}>
            <IconActivity size={13} />
            {tr('Замер скорости', 'Speedtest')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenStability}>
            <IconShield size={13} />
            {tr('Стабильность / TLS / SNI', 'Stability / TLS / SNI')}
          </button>
        </div>
      </section>

      {/* @tachyon-full-only:start */}
      {(canAiDoctor || canFuzzer) && (
        <section class="tachyon_diagnostic-action-group ty-stack" style={{ gap: '10px' }}>
          <header style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
            <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12.5px' }}>
              <IconSparkles size={13} />
              {tr('Автоматическая диагностика', 'Automated Diagnostics')}
            </b>
            <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>
              DOCTOR
            </span>
          </header>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(175px, 1fr))', gap: '8px' }}>
            {canAiDoctor && props.onOpenAiDoctor && (
              <button type="button" class="btn btn-primary btn-sm" onClick={props.onOpenAiDoctor}>
                <IconSparkles size={13} />
                AI Doctor
              </button>
            )}
            {canAiDoctor && props.onOpenAiChat && (
              <button type="button" class="btn btn-sm" onClick={props.onOpenAiChat}>
                <IconSparkles size={13} />
                {tr('AI Чат', 'AI Chat')}
              </button>
            )}
            {canFuzzer && props.onOpenFuzzer && (
              <button type="button" class="btn btn-sm" onClick={props.onOpenFuzzer}>
                <IconWrench size={13} />
                {tr('Подбор стратегии', 'Strategy Fuzzer')}
              </button>
            )}
          </div>
        </section>
      )}
      {/* @tachyon-full-only:end */}

      <section class="tachyon_diagnostic-action-group ty-stack" style={{ gap: '10px' }}>
        <header style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
          <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '12.5px' }}>
            <IconWrench size={13} />
            {tr('Отчёты и поддержка', 'Reports & Support')}
          </b>
          <span class="ty-muted" style={{ fontSize: '11px', fontFamily: 'var(--mono)' }}>
            EXPORT
          </span>
        </header>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
          <button
            type="button"
            class="btn btn-sm"
            disabled={busyAction === 'bugreport'}
            onClick={() => void handleBugReport()}
          >
            <IconDownload size={13} />
            {busyAction === 'bugreport'
              ? tr('Сборка YAML...', 'Generating...')
              : tr('Сгенерировать баг-репорт', 'Generate bug report')}
          </button>
          <button type="button" class="btn btn-sm" onClick={props.onOpenSupport}>
            <IconWrench size={13} />
            {tr('Пакет поддержки / Blackbox', 'Support Bundle / Blackbox')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            onClick={() => appStore.setState({ activeNav: 'monitoring' })}
          >
            <IconActivity size={13} />
            {tr('Открыть мониторинг', 'Open monitoring')}
          </button>
        </div>
      </section>
    </div>
  );
}
