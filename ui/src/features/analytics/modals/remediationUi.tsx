import { useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { confirmDialog } from '../../../components/ConfirmDialog';
import { tr } from '../../../i18n';
import { refreshStatus } from '../../../store/appStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asRecord, asString, extractErrorMessage } from '../helpers';

export interface RemediationStepRef {
  fix_id?: string;
  patch?: JsonRecord;
}

export interface FixOutcomeInfo {
  state: 'resolved' | 'unresolved' | 'rollback' | 'cooldown' | 'error';
  tone: 'success' | 'warn' | 'error';
  badge: string;
  text: string;
  delta: string;
}

export const UNRESOLVED_MSG = () => tr('Выполнено, но проблема сохраняется', 'Applied, issue persists');

export function parseFixOutcome(res: JsonRecord): FixOutcomeInfo {
  const st = asString(res.status).toLowerCase();
  const delta =
    typeof res.before_findings === 'number' && typeof res.after_findings === 'number'
      ? `${res.before_findings} → ${res.after_findings}`
      : '';
  const msg = asString(res.message || res.error);
  const tail = delta ? ` (${delta})` : '';
  const mk = (
    state: FixOutcomeInfo['state'],
    tone: FixOutcomeInfo['tone'],
    badge: string,
    fb = badge,
  ): FixOutcomeInfo => ({ state, tone, badge, text: `${msg || fb}${tail}`, delta });

  const errLbl = tr('Ошибка', 'Error');
  if (asBool(res.cooldown_blocked, false)) return mk('cooldown', 'warn', 'Cooldown');
  if (st === 'rolled_back' || asBool(res.rolled_back, false)) return mk('rollback', 'warn', tr('Откат', 'Rollback'));
  if (st === 'failed' || Boolean(res.error) || asBool(res.requires_confirmation, false)) return mk('error', 'error', errLbl);
  if (st === 'unresolved' || res.target_resolved === false) return mk('unresolved', 'warn', tr('Сохраняется', 'Unresolved'), UNRESOLVED_MSG());
  if (st === 'resolved' || asBool(res.ok, false)) return mk('resolved', 'success', tr('Исправлено', 'Fixed'));
  return mk('error', 'error', errLbl);
}

export async function runRemediationWithPreview(opts: {
  step: RemediationStepRef;
  label: string;
  risk: string;
  description?: string;
  writesFlash?: boolean;
}): Promise<JsonRecord | null> {
  const needsConfirm = Boolean(opts.step.patch) || opts.risk === 'config_change' || opts.risk === 'disruptive';
  if (needsConfirm) {
    const dry = asRecord(
      await endpoints.diagnostics.remediationExecute({ steps: [opts.step], dry_run: true, confirm_high_risk: false }),
    );
    const first = asRecord(asArray(dry.results)[0] ?? dry);
    if (first.error && first.ok === false) return first;
    const prev = asRecord(first.preview);
    const lines = [opts.description || asString(first.message) || opts.label];
    const ch = asArray(prev.changes).map(asRecord);
    if (ch.length) {
      lines.push('');
      for (const c of ch) lines.push(`${asString(c.label || c.path)}: ${asString(c.before, '—')} → ${asString(c.after, '—')}`);
    }
    const impact = asString(prev.restart_impact || (opts.risk === 'disruptive' ? 'cold_restart' : 'none'));
    const flash = typeof prev.writes_flash === 'boolean' ? prev.writes_flash : Boolean(opts.writesFlash);
    lines.push('', `restart: ${impact} · flash: ${flash ? 'yes' : 'no'}`);
    const ok = await confirmDialog({
      title: opts.label,
      message: lines.join('\n'),
      confirmLabel: tr('Применить', 'Apply'),
      danger: opts.risk === 'disruptive',
    });
    if (!ok) return null;
  }
  const exec = asRecord(
    await endpoints.diagnostics.remediationExecute({
      steps: [opts.step],
      dry_run: false,
      confirm_high_risk: needsConfirm,
    }),
  );
  return asRecord(asArray(exec.results)[0] ?? exec);
}

/* @tachyon-full-only:start */
export interface RemediationStepItem {
  fixId: string;
  label: string;
  reason: string;
  riskTier: string;
  advisoryOnly: boolean;
  patch?: JsonRecord;
}

export function parseRemediationSteps(raw: unknown): RemediationStepItem[] {
  return asArray(raw)
    .map((item) => {
      const s = asRecord(item);
      const patch = s.patch && typeof s.patch === 'object' && !Array.isArray(s.patch) ? (s.patch as JsonRecord) : undefined;
      return {
        fixId: asString(s.fix_id),
        label: asString(s.label, asString(s.fix_id)),
        reason: asString(s.reason),
        riskTier: asString(s.risk_tier, 'safe'),
        advisoryOnly: asBool(s.advisory_only, false),
        patch,
      };
    })
    .filter((s) => Boolean(s.fixId || s.patch));
}

export function ToolTraceDetails({ trace }: { trace?: JsonRecord[] }) {
  if (!trace?.length) return null;
  return (
    <details style={{ fontSize: '11.5px', color: 'var(--text2)' }}>
      <summary style={{ cursor: 'pointer' }}>
        {tr('Проверенные инструменты', 'Tools checked')}: {trace.length}
      </summary>
      <div class="ty-stack" style={{ gap: '3px', marginTop: '4px', paddingLeft: '10px' }}>
        {trace.map((t, i) => (
          <div key={i} class="mono" style={{ fontSize: '11px' }}>
            {asString(t.tool, 'tool')} ({typeof t.duration_ms === 'number' ? `${t.duration_ms}ms` : '—'})
            {asString(t.summary) ? ` — ${asString(t.summary)}` : ''}
          </div>
        ))}
      </div>
    </details>
  );
}

export function RemediationStepButtons({
  steps,
  keyPrefix,
  compact,
}: {
  steps: RemediationStepItem[];
  keyPrefix: string;
  compact?: boolean;
}) {
  const [states, setStates] = useState<Record<string, FixOutcomeInfo | { state: 'applying' }>>({});
  if (!steps.length) return null;

  const apply = async (step: RemediationStepItem, key: string) => {
    setStates((p) => ({ ...p, [key]: { state: 'applying' } }));
    try {
      const res = await runRemediationWithPreview({
        step: step.patch ? { patch: step.patch } : { fix_id: step.fixId },
        label: step.label,
        risk: step.patch ? 'config_change' : step.riskTier,
        description: step.reason,
        writesFlash: Boolean(step.patch || step.riskTier === 'config_change'),
      });
      if (!res) {
        setStates((p) => {
          const n = { ...p };
          delete n[key];
          return n;
        });
        return;
      }
      const out = parseFixOutcome(res);
      setStates((p) => ({ ...p, [key]: out }));
      if (out.state === 'resolved') void refreshStatus();
      showToast(out.text, out.tone);
    } catch (err) {
      const msg = extractErrorMessage(err, tr('Ошибка', 'Error'));
      setStates((p) => ({ ...p, [key]: { state: 'error', tone: 'error', badge: tr('Ошибка', 'Error'), text: msg, delta: '' } }));
      showToast(msg, 'error');
    }
  };

  return (
    <div style={compact ? { display: 'flex', gap: '6px', flexWrap: 'wrap' } : undefined} class={compact ? undefined : 'ty-stack'}>
      {steps.map((step, i) => {
        const key = `${keyPrefix}-${step.fixId || 'patch'}-${i}`;
        if (step.advisoryOnly) {
          return (
            <span key={key} class="badge badge-off" title={step.reason}>
              {step.label}
            </span>
          );
        }
        const st = states[key];
        const toneCls =
          st && 'tone' in st
            ? st.tone === 'success'
              ? 'badge badge-ok'
              : st.tone === 'warn'
                ? 'badge badge-warn'
                : 'badge badge-danger'
            : '';
        return (
          <span key={key} style={{ display: 'inline-flex', gap: '6px', alignItems: 'center', flexWrap: 'wrap' }}>
            <button
              type="button"
              class={`btn btn-sm${step.patch || step.riskTier === 'config_change' ? ' btn-primary' : ''}`}
              style={step.riskTier === 'disruptive' ? { borderColor: 'var(--danger-border)', color: 'var(--danger)' } : undefined}
              title={compact ? step.reason : `${step.reason} [${step.riskTier}]`}
              disabled={st?.state === 'applying' || st?.state === 'resolved'}
              onClick={() => void apply(step, key)}
            >
              {st?.state === 'applying' ? tr('Применение...', 'Applying...') : step.label}
            </button>
            {st && 'badge' in st && (
              <span class={toneCls} title={st.text}>
                {st.badge}{st.delta ? ` (${st.delta})` : ''}
              </span>
            )}
          </span>
        );
      })}
    </div>
  );
}
/* @tachyon-full-only:end */
