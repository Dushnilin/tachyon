import { useCallback, useState } from 'preact/hooks';
import { IconCopy, IconServer } from '../../../components/Icons';
import { tr } from '../../../i18n';
import type { ScreenProps } from '../../../shell/screenRegistry';
import { useAppSelector } from '../../../store/appStore';
import { showToast } from '../../../store/toastStore';
import { asNumber, asRecord, asString, copyText, formatUptime, prettyBytes } from '../helpers';
import '../../../styles/analytics.css';
import { CoreTelemetryWorkbench } from './CoreTelemetryWorkbench';
import { HealthChecksPanel } from './HealthChecksPanel';
import {
  openDnsBenchmarkModal,
  openLeakCheckModal,
  openMtuScanModal,
  openSpeedtestModal,
  openStabilityModal,
} from './NetworkModals';
import { OperationsDock } from './OperationsDock';
import { openRouteExplainModal, openServiceCheckModal, openSupportModal } from './RoutingModals';
/* @tachyon-full-only:start */
import { openAiChatModal, openAiDoctorModal } from './AiDoctorModal';
import { openStrategyFuzzerModal } from './StrategyFuzzerModal';
/* @tachyon-full-only:end */

export default function DiagnosticView(_props: ScreenProps) {
  const bootstrap = useAppSelector((s) => s.bootstrap);
  const status = useAppSelector((s) => s.status);
  const [liveRss, setLiveRss] = useState(0);

  const system = asRecord(bootstrap?.system);
  const platform = asRecord(bootstrap?.platform);
  const model = asString(system.router_model ?? platform.model, 'Router');
  const fw = asString(system.firewall_backend ?? platform.firewall_backend, 'nftables');
  const coreRunning = Boolean(status?.running ?? status?.core_running);
  const coreVersion = asString(status?.version ?? bootstrap?.version, '—');
  const uptime = asNumber(status?.uptime, 0);
  const sysMemUsed = asNumber(system.mem_used_bytes, 0);
  const sysMemTotal = asNumber(system.mem_total_bytes, 0);

  const handleMemoryUpdated = useCallback((rssBytes: number) => {
    setLiveRss(rssBytes);
  }, []);

  const handleCopySysInfo = async () => {
    const lines = [
      `Model: ${model}`,
      `Version: ${coreVersion}`,
      `Core: ${coreRunning ? 'running' : 'stopped'}`,
      `Uptime: ${formatUptime(uptime)}`,
      `Firewall: ${fw}`,
      liveRss > 0 ? `Core RSS: ${prettyBytes(liveRss)}` : '',
      sysMemTotal > 0 ? `RAM: ${prettyBytes(sysMemUsed)} / ${prettyBytes(sysMemTotal)}` : '',
    ].filter(Boolean);
    const ok = await copyText(lines.join('\n'));
    showToast(
      ok
        ? tr('Системная информация скопирована', 'System info copied')
        : tr('Не удалось скопировать', 'Copy failed'),
      ok ? 'success' : 'warn',
    );
  };

  return (
    <div id="diagnostic-status" class="tachyon_diagnostic-page">
      <section class="tachyon_diagnostic-system-strip" aria-label={tr('Системная телеметрия', 'System telemetry')}>
        <div>
          <div class="ty-muted" style={{ fontSize: '11px', display: 'flex', alignItems: 'center', gap: '4px' }}>
            <IconServer size={12} />
            {tr('Узел', 'Node')}
          </div>
          <div style={{ fontWeight: 600, fontSize: '13px', marginTop: '2px' }}>{model}</div>
        </div>
        <div>
          <div class="ty-muted" style={{ fontSize: '11px' }}>{tr('Ядро', 'Core')}</div>
          <div style={{ display: 'flex', alignItems: 'center', gap: '6px', marginTop: '2px' }}>
            <span class={`badge ${coreRunning ? 'badge-ok' : 'badge-danger'}`}>
              {coreRunning ? tr('Работает', 'Running') : tr('Остановлено', 'Stopped')}
            </span>
            <span style={{ fontSize: '12px', fontFamily: 'var(--mono)' }}>{coreVersion}</span>
          </div>
        </div>
        <div>
          <div class="ty-muted" style={{ fontSize: '11px' }}>{tr('Аптайм', 'Uptime')}</div>
          <div style={{ fontWeight: 600, fontSize: '13px', marginTop: '2px', fontVariantNumeric: 'tabular-nums' }}>
            {uptime > 0 ? formatUptime(uptime) : '—'}
          </div>
        </div>
        <div>
          <div class="ty-muted" style={{ fontSize: '11px' }}>{tr('Память', 'Memory')}</div>
          <div style={{ fontWeight: 600, fontSize: '13px', marginTop: '2px', fontVariantNumeric: 'tabular-nums' }}>
            {liveRss > 0
              ? prettyBytes(liveRss)
              : sysMemTotal > 0
                ? `${prettyBytes(sysMemUsed)} / ${prettyBytes(sysMemTotal)}`
                : '—'}
          </div>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: '8px' }}>
          <div>
            <div class="ty-muted" style={{ fontSize: '11px' }}>Firewall</div>
            <div style={{ fontWeight: 600, fontSize: '13px', marginTop: '2px', fontFamily: 'var(--mono)' }}>
              {fw}
            </div>
          </div>
          <button
            type="button"
            class="btn btn-sm"
            onClick={() => void handleCopySysInfo()}
            aria-label={tr('Копировать системную информацию', 'Copy system info')}
          >
            <IconCopy size={12} />
          </button>
        </div>
      </section>

      <CoreTelemetryWorkbench onMemoryUpdated={handleMemoryUpdated} />

      <div
        style={{
          display: 'grid',
          gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 340px), 1fr))',
          gap: '12px',
          alignItems: 'start',
        }}
      >
        <HealthChecksPanel />
        <OperationsDock
          onOpenDnsBenchmark={openDnsBenchmarkModal}
          onOpenLeakCheck={openLeakCheckModal}
          onOpenMtuScan={openMtuScanModal}
          onOpenSpeedtest={openSpeedtestModal}
          onOpenStability={openStabilityModal}
          onOpenRouteExplain={openRouteExplainModal}
          onOpenServiceCheck={openServiceCheckModal}
          onOpenSupport={openSupportModal}
          /* @tachyon-full-only:start */
          onOpenAiDoctor={openAiDoctorModal}
          onOpenAiChat={openAiChatModal}
          onOpenFuzzer={openStrategyFuzzerModal}
          /* @tachyon-full-only:end */
        />
      </div>
    </div>
  );
}
