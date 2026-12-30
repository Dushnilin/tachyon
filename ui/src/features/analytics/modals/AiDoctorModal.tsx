/* @tachyon-full-only:start */
import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import {
  IconCheck,
  IconClose,
  IconCopy,
  IconCpu,
  IconGlobe,
  IconRefresh,
  IconServer,
  IconShield,
  IconSparkles,
  IconWarning,
  IconWrench,
} from '../../../components/Icons';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore, refreshStatus } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asNumber, asRecord, asString, copyText, extractErrorMessage, isEntwarePlatform, isOpenWrtOnlyFix } from '../helpers';
import { AiDoctorMarkdown } from './AiDoctorMarkdown';
import { loadLanClientsForModal, type LanClientItem } from './lanClientsHelper';
import {
  parseRemediationSteps,
  type RemediationStepItem,
  RemediationStepButtons,
  ToolTraceDetails,
} from './remediationUi';

const AI_DOCTOR_HISTORY_KEY = 'tachyon_ai_doctor_history';

interface AiDoctorHistoryEntry {
  timestamp: string;
  rootCause: string;
  report: string;
  quickFixes: string[];
  mode?: string;
}

interface StatusNode {
  name: string;
  status: 'OK' | 'WARN' | 'FAIL';
  detail: string;
}

function loadHistory(): AiDoctorHistoryEntry[] {
  try {
    const raw = localStorage.getItem(AI_DOCTOR_HISTORY_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed)
      ? parsed.map((entry) => {
          const e = asRecord(entry);
          return {
            timestamp: asString(e.timestamp),
            rootCause: asString(e.rootCause, asString(e.root_cause)),
            report: asString(e.report, asString(e.analysis)),
            quickFixes: asArray(e.quickFixes).map(String),
            mode: asString(e.mode),
          };
        })
      : [];
  } catch {
    return [];
  }
}

function saveHistory(entry: AiDoctorHistoryEntry): AiDoctorHistoryEntry[] {
  const next = [entry, ...loadHistory()].slice(0, 5);
  try {
    localStorage.setItem(AI_DOCTOR_HISTORY_KEY, JSON.stringify(next));
  } catch {
    // Ignore storage quota errors.
  }
  return next;
}

function parseNodes(backendNodes: unknown): StatusNode[] {
  return asArray(backendNodes)
    .map((n) => {
      const nr = asRecord(n);
      const name = asString(nr.label || nr.name || nr.id);
      if (!name) return null;
      const st = asString(nr.status).toLowerCase();
      const status: StatusNode['status'] =
        st === 'fail' || st === 'err' || st === 'error'
          ? 'FAIL'
          : st === 'warn' || st === 'warning'
            ? 'WARN'
            : 'OK';
      return { name, status, detail: asString(nr.detail) };
    })
    .filter((n): n is StatusNode => Boolean(n));
}

function deviceCategoryIcon(hostname: string) {
  const h = hostname.toLowerCase();
  if (/tv|samsung|lg|bravia|roku|appletv/.test(h)) return <IconServer size={14} />;
  if (/phone|iphone|android|pixel|xiaomi|galaxy/.test(h)) return <IconCpu size={14} />;
  if (/mac|pc|laptop|desktop|thinkpad/.test(h)) return <IconCpu size={14} />;
  if (/playstation|ps4|ps5|xbox|switch|nintendo/.test(h)) return <IconShield size={14} />;
  return <IconServer size={14} />;
}

export function AiDoctorModalContent({ modalId, autoRun = true }: { modalId: string; autoRun?: boolean }) {
  const isEntware = isEntwarePlatform(appStore.getState().bootstrap?.platform);
  const [activeTab, setActiveTab] = useState<'diagnosis' | 'devices' | 'history'>('diagnosis');
  const [query, setQuery] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [mode, setMode] = useState('');
  const [llmError, setLlmError] = useState('');
  const [modelAdjusted, setModelAdjusted] = useState('');
  const [toolTrace, setToolTrace] = useState<JsonRecord[]>([]);
  const [rootCause, setRootCause] = useState('');
  const [confidence, setConfidence] = useState(0);
  const [report, setReport] = useState('');
  const [nodes, setNodes] = useState<StatusNode[]>([]);
  const [steps, setSteps] = useState<RemediationStepItem[]>([]);
  const [confirmRestore, setConfirmRestore] = useState(false);
  const [history, setHistory] = useState<AiDoctorHistoryEntry[]>(loadHistory);
  const [expandedHistory, setExpandedHistory] = useState<Record<number, boolean>>({ 0: true });

  const [lanClients, setLanClients] = useState<LanClientItem[]>([]);
  const [loadingClients, setLoadingClients] = useState(false);
  const [togglingIp, setTogglingIp] = useState<string | null>(null);

  const hydrateResponse = (raw: unknown, persistHistory: boolean) => {
    const rec = asRecord(raw);
    const nextReport = asString(rec.report, asString(rec.analysis));
    const nextRoot = asString(rec.root_cause);
    const nextMode = asString(rec.mode);
    const nextSteps = parseRemediationSteps(rec.remediation_plan).filter(
      (s) => !(isEntware && !s.patch && isOpenWrtOnlyFix(s.fixId)),
    );
    if (!nextReport && !nextRoot) return;
    setMode(nextMode);
    setLlmError(asString(rec.llm_error).trim());
    setModelAdjusted(asString(rec.model_adjusted).trim());
    setToolTrace(asArray(rec.tool_trace).map(asRecord));
    setRootCause(nextRoot);
    setConfidence(asNumber(rec.confidence, 0));
    setReport(nextReport);
    setSteps(nextSteps);
    setNodes(parseNodes(rec.pipeline_nodes ?? rec.nodes));
    if (persistHistory) {
      setHistory(
        saveHistory({
          timestamp: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
          rootCause: nextRoot || tr('Отчёт диагностики', 'Diagnostic report'),
          report: nextReport,
          quickFixes: nextSteps.map((s) => s.fixId).filter(Boolean),
          mode: nextMode,
        }),
      );
    }
  };

  useEffect(() => {
    void endpoints.diagnostics
      .aiDoctorLast()
      .then((res) => {
        const rec = asRecord(res);
        if (asString(rec.status) !== 'idle' && (asString(rec.report) || asString(rec.analysis) || asString(rec.root_cause))) {
          hydrateResponse(rec, false);
        }
      })
      .catch(() => undefined);
    if (autoRun) {
      void runAnalysis();
    }
  }, []);

  const runAnalysis = async () => {
    setLoading(true);
    setError('');
    try {
      const aiRes = await endpoints.diagnostics.aiDoctor(query.trim() ? { query: query.trim() } : {});
      hydrateResponse(aiRes, true);
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
    } finally {
      setLoading(false);
    }
  };

  const loadClients = async () => {
    setLoadingClients(true);
    try {
      setLanClients(await loadLanClientsForModal());
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setLoadingClients(false);
    }
  };

  const handleToggleBypass = async (client: LanClientItem) => {
    const nextBypass = client.mode !== 'direct';
    const key = client.ip || client.mac;
    setTogglingIp(key);
    try {
      const res = asRecord(
        await endpoints.devices.setBypass({
          ip: client.ip || undefined,
          mac: client.mac || undefined,
          bypass: nextBypass,
        }),
      );
      if (res.success === false || res.ok === false) {
        throw new Error(asString(res.error, tr('Ошибка', 'Error')));
      }
      const newModeRaw = asString(res.mode).toLowerCase();
      const newMode: 'direct' | 'proxied' =
        newModeRaw === 'direct' ? 'direct' : newModeRaw === 'proxied' ? 'proxied' : nextBypass ? 'direct' : 'proxied';
      setLanClients((prev) =>
        prev.map((c) => ((c.ip || c.mac) === key ? { ...c, mode: newMode } : c)),
      );
      showToast(
        tr(`Режим обновлён для ${client.hostname}`, `Updated ${client.hostname}`),
        'success',
      );
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setTogglingIp(null);
    }
  };

  const handleCopySupportReport = async () => {
    const nodeSummary = nodes.map((n) => `${n.name}: ${n.status}`).join(' | ');
    const fixSummary = steps.length ? steps.map((s) => s.label).join(', ') : tr('Нет', 'None');
    const clientsSummary = lanClients.length
      ? lanClients.map((c) => `- ${c.hostname} (${c.ip}, ${c.mac.slice(0, 8)}**): ${c.mode.toUpperCase()}`).join('\n')
      : tr('Нет загруженных устройств', 'No devices loaded');
    const text = [
      '# Tachyon AI Doctor Report',
      `Generated: ${new Date().toISOString()}`,
      `Nodes: ${nodeSummary}`,
      `Fixes: ${fixSummary}`,
      '',
      '## Diagnosis:',
      report || rootCause || '—',
      '',
      '## LAN Devices:',
      clientsSummary,
    ].join('\n');
    const ok = await copyText(text);
    showToast(
      ok
        ? tr('Отчёт поддержки скопирован', 'Support report copied')
        : tr('Ошибка', 'Error'),
      ok ? 'success' : 'error',
    );
  };

  const handleRestoreDirect = async () => {
    if (!confirmRestore) {
      setConfirmRestore(true);
      return;
    }
    setConfirmRestore(false);
    try {
      await endpoints.diagnostics.quickFix({ fix_id: 'restore_native_internet' });
      void refreshStatus();
      showToast(
        tr('Прямой интернет восстановлен (Tachyon остановлен)', 'Native direct internet restored'),
        'success',
      );
      closeModal(modalId);
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="ty-fuzzer-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'diagnosis'}
          class={`btn btn-sm${activeTab === 'diagnosis' ? ' btn-primary' : ''}`}
          onClick={() => setActiveTab('diagnosis')}
        >
          {tr('Текущая диагностика', 'Current Diagnosis')}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'devices'}
          class={`btn btn-sm${activeTab === 'devices' ? ' btn-primary' : ''}`}
          onClick={() => {
            setActiveTab('devices');
            if (lanClients.length === 0) void loadClients();
          }}
        >
          {tr('Устройства LAN', 'LAN Devices')} {lanClients.length > 0 ? `(${lanClients.length})` : ''}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'history'}
          class={`btn btn-sm${activeTab === 'history' ? ' btn-primary' : ''}`}
          onClick={() => {
            setHistory(loadHistory());
            setActiveTab('history');
          }}
        >
          {tr('История', 'History')} ({history.length})
        </button>
      </div>

      {activeTab === 'diagnosis' && (
        <div class="ty-stack" style={{ gap: '10px' }}>
          <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
            <input
              type="text"
              class="ty-input"
              style={{ flex: '1 1 220px' }}
              value={query}
              onInput={(e) => setQuery((e.currentTarget as HTMLInputElement).value)}
              placeholder={tr('Опишите симптом (необязательно)...', 'Describe symptom (optional)...')}
            />
            <button type="button" class="btn btn-primary btn-sm" disabled={loading} onClick={() => void runAnalysis()}>
              <IconSparkles size={13} />
              {loading
                ? tr('Анализ...', 'Analyzing...')
                : report || rootCause
                  ? tr('Повторить анализ', 'Re-run Analysis')
                  : tr('Запустить AI Doctor', 'Run AI Doctor')}
            </button>
          </div>

          {nodes.length > 0 && (
            <div class="ty-ai-nodes">
              {nodes.map((node) => {
                const cls =
                  node.status === 'OK'
                    ? 'badge badge-ok'
                    : node.status === 'WARN'
                      ? 'badge badge-warn'
                      : 'badge badge-danger';
                return (
                  <span key={node.name} class={cls} title={node.detail} style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
                    <span>{node.name}</span>
                    {node.status === 'OK' ? (
                      <IconCheck size={11} />
                    ) : node.status === 'WARN' ? (
                      <IconWarning size={11} />
                    ) : (
                      <IconClose size={11} />
                    )}
                    <span>{node.status}</span>
                  </span>
                );
              })}
            </div>
          )}

          {error && (
            <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
              {error}
            </div>
          )}

          {(mode === 'local_fallback' || llmError) && (
            <div class="ty-verdict-card is-warn" style={{ flexDirection: 'row', alignItems: 'center', gap: '8px', padding: '8px 10px', fontSize: '12px' }}>
              <IconWarning size={14} />
              <span>LLM fallback: {llmError || tr('локальный режим', 'local mode')}</span>
            </div>
          )}

          {modelAdjusted && (
            <div class="ty-muted" style={{ fontSize: '11.5px' }}>{modelAdjusted}</div>
          )}

          {(rootCause || mode || confidence > 0) && (
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '6px' }}>
              <strong style={{ fontSize: '13px' }}>{rootCause}</strong>
              <div style={{ display: 'flex', gap: '6px' }}>
                {mode && <span class="badge badge-proto">{mode}</span>}
                {confidence > 0 && <span class="badge badge-ok">{Math.round(confidence * 100)}%</span>}
              </div>
            </div>
          )}

          {report && <AiDoctorMarkdown report={report} />}

          <ToolTraceDetails trace={toolTrace} />

          {steps.length > 0 && (
            <div class="ty-fuzzer-card">
              <div style={{ fontWeight: 600, fontSize: '12px', display: 'inline-flex', alignItems: 'center', gap: '6px' }}>
                <IconWrench size={13} />
                <span>{tr('Рекомендуемые исправления', 'Recommended Quick Fixes')}</span>
              </div>
              <RemediationStepButtons steps={steps} keyPrefix="ai" />
            </div>
          )}
        </div>
      )}

      {activeTab === 'devices' && (
        <div class="ty-stack" style={{ gap: '8px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
            <span style={{ fontWeight: 600, fontSize: '12.5px' }}>
              {tr('Подключённые устройства', 'Connected Devices')}: {lanClients.length}
            </span>
            <button type="button" class="btn btn-sm" disabled={loadingClients} onClick={() => void loadClients()}>
              <IconRefresh size={12} />
              {tr('Обновить', 'Refresh')}
            </button>
          </div>
          {loadingClients ? (
            <div class="ty-muted" style={{ textAlign: 'center', padding: '18px' }}>
              {tr('Загрузка устройств LAN...', 'Loading connected LAN devices...')}
            </div>
          ) : lanClients.length === 0 ? (
            <div class="ty-muted" style={{ textAlign: 'center', padding: '18px' }}>
              {tr('Активные клиенты DHCP не найдены.', 'No active DHCP clients found.')}
            </div>
          ) : (
            <div class="ty-stack" style={{ gap: '6px', maxHeight: '320px', overflowY: 'auto' }}>
              {lanClients.map((client) => {
                const isDirect = client.mode === 'direct';
                const key = client.ip || client.mac;
                return (
                  <div key={key} class="ty-ai-device-row">
                    <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                      {deviceCategoryIcon(client.hostname)}
                      <div>
                        <div style={{ fontWeight: 600, fontSize: '12.5px' }}>{client.hostname}</div>
                        <div class="ty-muted mono" style={{ fontSize: '11px' }}>
                          {client.ip} {client.mac ? `(${client.mac})` : ''}
                        </div>
                      </div>
                    </div>
                    <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
                      <span class={`badge ${isDirect ? 'badge-warn' : 'badge-ok'}`} style={{ display: 'inline-flex', alignItems: 'center', gap: '4px' }}>
                        {isDirect ? <IconGlobe size={11} /> : <IconShield size={11} />}
                        {isDirect ? tr('Прямой WAN', 'Direct') : tr('Прокси', 'Proxy')}
                      </span>
                      <button
                        type="button"
                        class="btn btn-sm"
                        disabled={togglingIp === key}
                        onClick={() => void handleToggleBypass(client)}
                      >
                        {isDirect ? tr('Через прокси', 'Route via Proxy') : tr('Прямой выход', 'Direct Bypass')}
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      {activeTab === 'history' && (
        <div class="ty-stack" style={{ gap: '8px', maxHeight: '340px', overflowY: 'auto' }}>
          {history.length === 0 ? (
            <div class="ty-muted" style={{ textAlign: 'center', padding: '18px' }}>
              {tr('История диагностики пока пуста.', 'No diagnostic history available yet.')}
            </div>
          ) : (
            history.map((item, idx) => {
              const open = Boolean(expandedHistory[idx]);
              return (
                <div key={`${item.timestamp}-${idx}`} class="ty-fuzzer-card">
                  <button
                    type="button"
                    style={{
                      display: 'flex',
                      justifyContent: 'space-between',
                      width: '100%',
                      border: 'none',
                      background: 'transparent',
                      padding: 0,
                      color: 'inherit',
                      cursor: 'pointer',
                      fontWeight: 600,
                      fontSize: '12px',
                    }}
                    onClick={() =>
                      setExpandedHistory((prev) => ({ ...prev, [idx]: !prev[idx] }))
                    }
                  >
                    <span>
                      #{history.length - idx} · {item.rootCause}
                    </span>
                    <span class="ty-muted ty-tabnum">{item.timestamp}</span>
                  </button>
                  {open && item.report && <AiDoctorMarkdown report={item.report} />}
                </div>
              );
            })
          )}
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn btn-sm" onClick={() => void handleCopySupportReport()}>
          <IconCopy size={13} />
          {tr('Скопировать отчёт поддержки', 'Copy Support Report')}
        </button>
        <button
          type="button"
          class="btn btn-danger btn-sm"
          onClick={() => void handleRestoreDirect()}
        >
          {confirmRestore
            ? tr('Подтвердить остановку Tachyon?', 'Confirm stopping Tachyon?')
            : tr('Восстановить прямой интернет (Остановить Tachyon)', 'Restore Native Internet (Stop Tachyon)')}
        </button>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openAiDoctorModal(options?: { autoRun?: boolean }): void {
  const modalId = 'diag-ai-doctor';
  openModal({
    id: modalId,
    title: 'AI Doctor',
    size: 'lg',
    content: <AiDoctorModalContent modalId={modalId} autoRun={options?.autoRun ?? true} />,
  });
}
/* @tachyon-full-only:end */
