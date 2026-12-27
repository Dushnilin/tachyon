import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';

const AI_DOCTOR_HISTORY_KEY = 'tachyon_ai_doctor_history';

interface AiDoctorHistoryEntry {
  timestamp: string;
  rootCause: string;
  analysis: string;
  mode: string;
}

interface RemediationStep {
  fixId: string;
  label: string;
  reason: string;
  riskTier: string;
  advisoryOnly: boolean;
}

function loadHistory(): AiDoctorHistoryEntry[] {
  try {
    const raw = localStorage.getItem(AI_DOCTOR_HISTORY_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    return Array.isArray(parsed) ? (parsed as AiDoctorHistoryEntry[]) : [];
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

function AiDoctorModalContent({ modalId }: { modalId: string }) {
  const [query, setQuery] = useState('');
  const [loading, setLoading] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [mode, setMode] = useState('');
  const [rootCause, setRootCause] = useState('');
  const [confidence, setConfidence] = useState(0);
  const [analysis, setAnalysis] = useState('');
  const [steps, setSteps] = useState<RemediationStep[]>([]);
  const [history, setHistory] = useState<AiDoctorHistoryEntry[]>(loadHistory);

  const runAiDoctor = async () => {
    setLoading(true);
    setError(null);
    try {
      const [aiRes] = await Promise.all([
        endpoints.diagnostics.aiDoctor(query.trim() ? { query: query.trim() } : {}),
        endpoints.diagnostics.doctor().catch(() => null),
      ]);
      const rec = asRecord(aiRes);
      const nextRoot = asString(rec.root_cause, tr('Проблем не выявлено', 'No root cause found'));
      const nextAnalysis = asString(rec.analysis, '');
      const nextMode = asString(rec.mode, 'local_fallback');
      const nextSteps = asArray(rec.remediation_plan).map((item) => {
        const s = asRecord(item);
        return {
          fixId: asString(s.fix_id),
          label: asString(s.label, asString(s.fix_id)),
          reason: asString(s.reason),
          riskTier: asString(s.risk_tier, 'safe'),
          advisoryOnly: asBool(s.advisory_only, false),
        };
      });
      setMode(nextMode);
      setRootCause(nextRoot);
      setConfidence(asNumber(rec.confidence, 0));
      setAnalysis(nextAnalysis);
      setSteps(nextSteps);
      setHistory(
        saveHistory({
          timestamp: new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }),
          rootCause: nextRoot,
          analysis: nextAnalysis,
          mode: nextMode,
        }),
      );
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка выполнения AI Doctor', 'AI Doctor failed')));
    } finally {
      setLoading(false);
    }
  };

  const applyFix = async (fixId: string, allowConfig = false) => {
    setFixingId(fixId);
    try {
      const res = asRecord(
        allowConfig
          ? await endpoints.diagnostics.doctorFix({ fix_ids: [fixId], allow_config: true })
          : await endpoints.diagnostics.quickFix({ fix_id: fixId }),
      );
      showToast(
        asString(res.message, tr('Исправление выполнено', 'Fix applied')),
        asBool(res.ok, true) ? 'success' : 'warn',
      );
    } catch (err) {
      showToast(
        extractErrorMessage(err, tr('Не удалось применить исправление', 'Fix failed')),
        'error',
      );
    } finally {
      setFixingId(null);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 220px' }}
          value={query}
          onInput={(e) => setQuery((e.currentTarget as HTMLInputElement).value)}
          placeholder={tr('Опишите проблему (необязательно)...', 'Describe symptom (optional)...')}
        />
        <button
          type="button"
          class="btn btn-primary"
          disabled={loading}
          onClick={() => void runAiDoctor()}
        >
          {loading ? tr('Анализ...', 'Analyzing...') : tr('Запустить AI Doctor', 'Run AI Doctor')}
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      {rootCause && (
        <div class="card ty-stack" style={{ gap: '8px' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
            <strong style={{ fontSize: '13px' }}>{rootCause}</strong>
            <div style={{ display: 'flex', gap: '6px' }}>
              <span class="badge badge-proto">{mode}</span>
              {confidence > 0 && (
                <span class="badge badge-ok">{Math.round(confidence * 100)}%</span>
              )}
            </div>
          </div>
          {analysis && (
            <pre class="logs-box" style={{ maxHeight: '220px', margin: 0, fontSize: '12px' }}>
              {analysis}
            </pre>
          )}
        </div>
      )}

      {steps.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <b style={{ fontSize: '12.5px' }}>{tr('План исправлений', 'Remediation plan')}</b>
          {steps.map((step) => (
            <div key={step.fixId} class="tachyon-health-card" style={{ flexWrap: 'wrap' }}>
              <div style={{ flex: '1 1 200px', minWidth: 0 }}>
                <div style={{ fontSize: '12.5px', fontWeight: 600 }}>{step.label}</div>
                {step.reason && (
                  <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                    {step.reason}
                  </div>
                )}
              </div>
              {!step.advisoryOnly && step.fixId && (
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={fixingId === step.fixId}
                  onClick={() => void applyFix(step.fixId, step.riskTier === 'config_change')}
                >
                  {fixingId === step.fixId ? tr('Применение...', 'Applying...') : tr('Исправить', 'Fix')}
                </button>
              )}
            </div>
          ))}
        </div>
      )}

      {history.length > 0 && (
        <div class="ty-stack" style={{ gap: '6px' }}>
          <b style={{ fontSize: '12px' }} class="ty-muted">
            {tr('Последние отчёты', 'Recent reports')}
          </b>
          {history.map((item, idx) => (
            <div
              key={`${item.timestamp}-${idx}`}
              style={{
                display: 'flex',
                justifyContent: 'space-between',
                gap: '8px',
                fontSize: '12px',
                padding: '6px 8px',
                border: '1px solid var(--border)',
                borderRadius: 'var(--r-xs)',
              }}
            >
              <span>{item.rootCause}</span>
              <span class="ty-muted" style={{ fontVariantNumeric: 'tabular-nums' }}>
                {item.timestamp}
              </span>
            </div>
          ))}
        </div>
      )}

      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openAiDoctorModal(): void {
  const modalId = 'diag-ai-doctor';
  openModal({
    id: modalId,
    title: 'AI Doctor',
    size: 'lg',
    content: <AiDoctorModalContent modalId={modalId} />,
  });
}
