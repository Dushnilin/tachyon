import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import type { JsonRecord } from '../../../api/types';
import { IconCopy, IconRefresh, IconWrench } from '../../../components/Icons';
import { confirmDialog } from '../../../components/ConfirmDialog';
import { ModalActions } from '../../../components/Modal';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { closeModal, openModal } from '../../../store/modalStore';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, copyText, extractErrorMessage, isEntwarePlatform, isOpenWrtOnlyFix } from '../helpers';
import { parseFixOutcome, runRemediationWithPreview, UNRESOLVED_MSG } from './remediationUi';

interface CatalogEntry {
  risk: string;
  desc: string;
  flash: boolean;
  applicable?: boolean;
}

function riskBadge(risk: string): { label: string; cls: string } {
  if (risk === 'config_change') return { label: tr('Изменение конфига', 'Config change'), cls: 'badge badge-warn' };
  if (risk === 'disruptive') return { label: tr('С перезапуском', 'Disruptive'), cls: 'badge badge-proto' };
  if (risk === 'advisory') return { label: tr('Рекомендация', 'Advisory'), cls: 'badge badge-off' };
  return { label: tr('Безопасно', 'Safe'), cls: 'badge badge-ok' };
}

function fmtTs(ts: number): string {
  if (!ts) return '—';
  try {
    return new Date(ts > 1e12 ? ts : ts * 1000).toLocaleString();
  } catch {
    return String(ts);
  }
}

function buildDoctorText(d: JsonRecord | null): string {
  if (!d) return '';
  const direct = asString(d.report).trim();
  if (direct) return direct;
  const lines: string[] = [];
  const sum = asString(d.summary).trim();
  if (sum) lines.push(sum);
  const total = asNumber(d.checks_total, 0);
  if (total > 0) lines.push(`${asNumber(d.checks_passed, 0)}/${total}`);
  const subs = asArray(d.subsystems).map(asRecord);
  if (subs.length > 0) {
    lines.push('', 'Subsystems:');
    for (const s of subs) {
      const det = asString(s.detail);
      lines.push(`- ${asString(s.name)}: ${asString(s.status, 'ok').toUpperCase()}${det ? ` — ${det}` : ''}`);
    }
  }
  const fnds = asArray(d.findings).map(asRecord);
  if (fnds.length > 0) {
    lines.push('', 'Findings:');
    for (const f of fnds) {
      const det = asString(f.detail);
      lines.push(`- [${asString(f.severity, 'warn')}] ${asString(f.title, asString(f.id))}${det ? `: ${det}` : ''}`);
    }
  }
  return lines.join('\n').trim();
}

export interface DoctorReportModalOptions {
  initialData?: JsonRecord | null;
  runFixOnOpen?: boolean;
}

function DoctorReportModalContent({ modalId, options }: { modalId: string; options?: DoctorReportModalOptions }) {
  const [tab, setTab] = useState<'diag' | 'journal' | 'text'>('diag');
  const [doctorData, setDoctorData] = useState<JsonRecord | null>(options?.initialData ?? null);
  const [catalog, setCatalog] = useState<Map<string, CatalogEntry>>(new Map());
  const [selfHeal, setSelfHeal] = useState<JsonRecord | null>(null);
  const [incidents, setIncidents] = useState<JsonRecord[]>([]);
  const [loading, setLoading] = useState(!options?.initialData);
  const [busyBatch, setBusyBatch] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [showSuppressed, setShowSuppressed] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadAll = useCallback(async (fixOpts?: { fix?: boolean; allowConfig?: boolean }) => {
    setError(null);
    if (fixOpts?.fix) setBusyBatch(true);
    else setLoading(true);
    try {
      let docRes: JsonRecord;
      if (fixOpts?.fix) {
        const planRes = asRecord(
          await endpoints.diagnostics.doctorFix({ allow_config: Boolean(fixOpts.allowConfig) }),
        );
        const failed = asArray(planRes.failed).map(asRecord);
        const unresolved = asArray(planRes.fixed)
          .map(asRecord)
          .some((x) => asString(x.status) === 'unresolved' || x.target_resolved === false);
        if (failed.length) {
          showToast(asString(failed[0].error || failed[0].message, tr('Ошибка', 'Error')), 'warn');
        } else if (unresolved) {
          showToast(UNRESOLVED_MSG(), 'warn');
        } else {
          showToast(tr('Восстановление завершено', 'Doctor repair completed'), 'success');
        }
        const finalReport = asRecord(planRes.final_report);
        docRes = Object.keys(finalReport).length
          ? {
              ...finalReport,
              fixed: planRes.fixed,
              failed: planRes.failed,
              skipped_needs_confirmation: planRes.skipped_needs_confirmation,
              advisory_only: planRes.advisory_only,
            }
          : planRes;
      } else {
        docRes = asRecord(await endpoints.diagnostics.doctor());
      }
      setDoctorData(docRes);

      const [catRes, shRes, incRes] = await Promise.allSettled([
        endpoints.diagnostics.fixesCatalog(),
        endpoints.diagnostics.selfHealStatus(),
        endpoints.diagnostics.incidents(),
      ]);
      if (catRes.status === 'fulfilled') {
        const map = new Map<string, CatalogEntry>();
        const raw = asRecord(catRes.value);
        for (const item of asArray(raw.fixes ?? raw.items ?? catRes.value)) {
          const rec = asRecord(item);
          const id = asString(rec.id);
          if (id) {
            map.set(id, {
              risk: asString(rec.risk_tier, 'safe'),
              desc: asString(rec.description),
              flash: asBool(rec.writes_flash, false),
              applicable: typeof rec.applicable === 'boolean' ? rec.applicable : undefined,
            });
          }
        }
        setCatalog(map);
      }
      if (shRes.status === 'fulfilled') setSelfHeal(asRecord(shRes.value));
      if (incRes.status === 'fulfilled') {
        const raw = asRecord(incRes.value);
        setIncidents(asArray(raw.incidents ?? raw.items ?? incRes.value).map(asRecord));
      }
    } catch (err) {
      setError(extractErrorMessage(err, tr('Ошибка', 'Error')));
    } finally {
      setLoading(false);
      setBusyBatch(false);
    }
  }, []);

  useEffect(() => {
    void loadAll(options?.runFixOnOpen ? { fix: true, allowConfig: false } : undefined);
  }, [loadAll, options?.runFixOnOpen]);

  const getCat = (fixId: string): CatalogEntry | undefined =>
    catalog.get(fixId) || catalog.get(fixId.split(':')[0]);

  const isEntware = isEntwarePlatform(appStore.getState().bootstrap?.platform);
  const isApplicable = (fid: string): boolean => {
    if (!fid) return true;
    const c = getCat(fid);
    if (c && typeof c.applicable === 'boolean') return c.applicable;
    return !(isEntware && isOpenWrtOnlyFix(fid));
  };

  const handleSingleFix = async (finding: JsonRecord) => {
    const fid = asString(finding.quick_fix_id);
    if (!fid) return;
    const cat = getCat(fid);
    setFixingId(fid);
    try {
      const res = await runRemediationWithPreview({
        step: { fix_id: fid },
        label: asString(finding.quick_fix_label, fid),
        risk: asString(finding.risk_tier) || cat?.risk || 'safe',
        description: cat?.desc || asString(finding.detail),
        writesFlash: cat?.flash,
      });
      if (!res) return;
      const out = parseFixOutcome(res);
      showToast(out.text, out.tone);
      await loadAll();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    } finally {
      setFixingId(null);
    }
  };

  const handleApplySkipped = async () => {
    const ok = await confirmDialog({
      title: tr('Применить изменения конфига', 'Apply config changes'),
      message: tr('Применить отложенные изменения конфига?', 'Apply pending config changes?'),
      confirmLabel: tr('Применить', 'Apply'),
    });
    if (ok) await loadAll({ fix: true, allowConfig: true });
  };

  const handleResetBackoff = async () => {
    try {
      await endpoints.diagnostics.selfHealResetBackoff();
      showToast(tr('Задержки backoff сброшены', 'Backoff counters reset'), 'success');
      await loadAll();
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка', 'Error')), 'error');
    }
  };

  const findings = asArray(doctorData?.findings)
    .map(asRecord)
    .filter((f) => isApplicable(asString(f.quick_fix_id)));
  const activeFindings = findings.filter((f) => !f.suppressed_by);
  const suppressedFindings = findings.filter((f) => Boolean(f.suppressed_by));
  const pipeline = asArray(doctorData?.pipeline_nodes).map(asRecord);
  const skipped = asArray(doctorData?.skipped_needs_confirmation)
    .map(asRecord)
    .filter((s) => isApplicable(asString(s.fix_id)));
  const advisory = asArray(doctorData?.advisory_only).map(asRecord);
  const sh = selfHeal ?? asRecord(doctorData?.self_heal_status);
  const backoffs = asArray(sh.active_backoffs).map(asRecord);
  const reportText = buildDoctorText(doctorData);
  const passed = asNumber(doctorData?.checks_passed, 0);
  const total = asNumber(doctorData?.checks_total, 0);
  const hasCritical = activeFindings.some((f) => asString(f.severity) === 'critical' || asString(f.severity) === 'error');
  const effectiveIncidents = incidents.length > 0 ? incidents : asArray(doctorData?.incidents).map(asRecord);

  const renderFindingCard = (f: JsonRecord, allowAction: boolean, idx: number) => {
    const fid = asString(f.quick_fix_id);
    const cat = fid ? getCat(fid) : undefined;
    const risk = fid ? (asString(f.risk_tier) || cat?.risk || 'safe') : 'advisory';
    const rb = riskBadge(risk);
    const sev = asString(f.severity, 'warning').toLowerCase();
    const rowCls = `ty-doctor-row ${sev === 'critical' || sev === 'error' ? 'is-critical' : sev === 'warning' || sev === 'warn' ? 'is-warning' : 'is-info'}`;
    const detail = asString(f.detail);
    return (
      <div key={asString(f.id, String(idx))} class={rowCls}>
        <div style={{ flex: '1 1 220px', minWidth: 0 }}>
          <div style={{ display: 'flex', gap: '6px', alignItems: 'center', flexWrap: 'wrap' }}>
            <strong style={{ fontSize: '12.5px' }}>{asString(f.title, asString(f.id))}</strong>
            <span class={rb.cls}>{rb.label}</span>
            {cat?.flash && <span class="badge badge-warn">flash</span>}
            {asBool(f.root_cause, false) && <span class="badge badge-danger">{tr('Первопричина', 'Root cause')}</span>}
          </div>
          {detail && <div class="ty-muted" style={{ fontSize: '12px', marginTop: '3px' }}>{detail}</div>}
          {cat?.desc && cat.desc !== detail && <div class="ty-muted" style={{ fontSize: '11px', marginTop: '2px' }}>{cat.desc}</div>}
          {asString(f.suppressed_by) && <div class="ty-muted" style={{ fontSize: '11px', marginTop: '2px' }}>{tr('Подавлено причиной:', 'Suppressed by:')} {asString(f.suppressed_by)}</div>}
        </div>
        {allowAction && fid && risk !== 'advisory' && (
          <button type="button" class="btn btn-sm" title={cat?.desc} disabled={fixingId === fid || busyBatch} onClick={() => void handleSingleFix(f)}>
            <IconWrench size={12} />
            {fixingId === fid ? '...' : asString(f.quick_fix_label, tr('Исправить', 'Fix'))}
          </button>
        )}
      </div>
    );
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="modal-tabs" role="tablist">
        <button type="button" role="tab" aria-selected={tab === 'diag'} class={`modal-tab${tab === 'diag' ? ' active' : ''}`} onClick={() => setTab('diag')}>
          {tr('Диагностика', 'Diagnostics')}
        </button>
        <button type="button" role="tab" aria-selected={tab === 'journal'} class={`modal-tab${tab === 'journal' ? ' active' : ''}`} onClick={() => setTab('journal')}>
          {tr('Журнал самовосстановления', 'Self-Heal Journal')} ({effectiveIncidents.length})
        </button>
        <button type="button" role="tab" aria-selected={tab === 'text'} class={`modal-tab${tab === 'text' ? ' active' : ''}`} onClick={() => setTab('text')}>
          {tr('Текстовый отчёт', 'Text Report')}
        </button>
      </div>

      {error && <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>{error}</div>}

      {loading && !doctorData ? (
        <div class="ty-muted" style={{ padding: '24px', textAlign: 'center', fontSize: '13px' }}>{tr('Выполнение диагностики...', 'Running diagnostics...')}</div>
      ) : (
        <>
          {tab === 'diag' && (
            <div class="ty-stack" style={{ gap: '10px', maxHeight: '58vh', overflowY: 'auto' }}>
              <div class={`tachyon-health-card ${hasCritical ? 'is-error' : activeFindings.length > 0 ? 'is-warn' : 'is-ok'}`} style={{ flexDirection: 'column', alignItems: 'stretch', gap: '4px' }}>
                <div style={{ display: 'flex', justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
                  <strong>{asString(doctorData?.summary, activeFindings.length === 0 ? tr('Проблем не обнаружено', 'No issues found') : `${tr('Найдено проблем:', 'Issues found:')} ${activeFindings.length}`)}</strong>
                  {total > 0 && <span style={{ fontFamily: 'var(--mono)', fontSize: '12px' }}>{passed}/{total}</span>}
                </div>
                {Object.keys(sh).length > 0 && (
                  <div class="ty-muted" style={{ fontSize: '11.5px' }}>
                    Watchdog: {asBool(sh.enabled, true) ? tr('вкл', 'on') : tr('выкл', 'off')} · {tr('режим', 'mode')}: {asString(sh.mode, 'safe_auto')} · actions/10m: {asNumber(sh.actions_10m, 0)} · flash/1h: {asNumber(sh.flash_writes_1h, 0)}
                  </div>
                )}
                {asBool(sh.emergency_bypass_active, false) && (
                  <div class="badge badge-warn" style={{ whiteSpace: 'normal' }}>
                    {tr('Активен аварийный прямой обход:', 'Emergency direct bypass active:')} {asString(sh.emergency_bypass_reason)}
                  </div>
                )}
              </div>

              {pipeline.length > 0 && (
                <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
                  {pipeline.map((node, idx) => {
                    const st = asString(node.status, 'ok').toLowerCase();
                    const cls = st === 'err' || st === 'fail' ? 'badge badge-danger' : st === 'warn' ? 'badge badge-warn' : st === 'suppressed' ? 'badge badge-off' : 'badge badge-ok';
                    return <span key={asString(node.id, String(idx))} class={cls}>{asString(node.label || node.name || node.id)}: {st.toUpperCase()}</span>;
                  })}
                </div>
              )}

              <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
                <button type="button" class="btn btn-primary btn-sm" disabled={busyBatch} onClick={() => void loadAll({ fix: true, allowConfig: false })}>
                  {busyBatch ? tr('Исправление...', 'Applying...') : tr('Исправить все безопасные (doctor --fix)', 'Run doctor --fix')}
                </button>
                {skipped.length > 0 && (
                  <button type="button" class="btn btn-sm" disabled={busyBatch} onClick={() => void handleApplySkipped()}>
                    {tr('Применить изменения конфига', 'Apply with config changes')} ({skipped.length})
                  </button>
                )}
                <button type="button" class="btn btn-sm" disabled={loading || busyBatch} onClick={() => void loadAll()}>
                  <IconRefresh size={12} />
                  {tr('Пересканировать', 'Re-scan')}
                </button>
              </div>

              {activeFindings.length > 0 ? (
                <div class="ty-stack" style={{ gap: '8px' }}>
                  {activeFindings.map((f, idx) => renderFindingCard(f, true, idx))}
                </div>
              ) : (
                <div class="tachyon-health-card is-ok" style={{ fontSize: '12.5px' }}>
                  {tr('Проблем не обнаружено', 'No issues found')}
                </div>
              )}

              {suppressedFindings.length > 0 && (
                <div class="ty-stack" style={{ gap: '6px' }}>
                  <button type="button" class="btn btn-sm" onClick={() => setShowSuppressed((v) => !v)}>
                    {showSuppressed ? '−' : '+'} {tr('Вторичные симптомы', 'Secondary symptoms')} ({suppressedFindings.length})
                  </button>
                  {showSuppressed && suppressedFindings.map((f, idx) => renderFindingCard(f, false, idx))}
                </div>
              )}

              {skipped.length > 0 && (
                <div class="ty-stack" style={{ gap: '6px' }}>
                  <span class="tachyon_diag-caption">{tr('Требует подтверждения', 'Needs confirmation')}</span>
                  {skipped.map((s, idx) => (
                    <div key={asString(s.fix_id, String(idx))} class="tachyon-health-card is-warn" style={{ fontSize: '12px' }}>
                      <span><strong>{asString(s.label || s.fix_id)}</strong> — {asString(s.reason || s.finding_title, 'config_change')}</span>
                      <span class="badge badge-warn">{asString(s.risk_tier, 'config_change')}</span>
                    </div>
                  ))}
                </div>
              )}

              {advisory.length > 0 && (
                <div class="ty-stack" style={{ gap: '6px' }}>
                  <span class="tachyon_diag-caption">{tr('Только рекомендации', 'Advisory only')}</span>
                  {advisory.map((a, idx) => (
                    <div key={asString(a.finding_id, String(idx))} class="tachyon-health-card" style={{ flexDirection: 'column', alignItems: 'flex-start', fontSize: '12px' }}>
                      <strong>{asString(a.title, asString(a.finding_id))}</strong>
                      {asString(a.detail) && <span class="ty-muted">{asString(a.detail)}</span>}
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {tab === 'journal' && (
            <div class="ty-stack" style={{ gap: '10px', maxHeight: '58vh', overflowY: 'auto' }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '8px' }}>
                <span class="ty-muted" style={{ fontSize: '12px' }}>
                  Watchdog: <strong>{asString(sh.watchdog_state, 'idle')}</strong> · {tr('Активных задержек:', 'Active backoffs:')} {backoffs.length}
                </span>
                <button type="button" class="btn btn-sm" onClick={() => void handleResetBackoff()}>
                  {tr('Сбросить backoff', 'Reset backoff')}
                </button>
              </div>
              {backoffs.length > 0 && (
                <div style={{ display: 'flex', flexWrap: 'wrap', gap: '6px' }}>
                  {backoffs.map((b, idx) => (
                    <span key={idx} class="badge badge-warn">{asString(b.action || b.target)} ({asNumber(b.retry_in_secs ?? b.remaining_secs, 0)}s)</span>
                  ))}
                </div>
              )}
              {effectiveIncidents.length === 0 ? (
                <div class="tachyon-health-card is-ok" style={{ fontSize: '12.5px' }}>{tr('Записей пока нет.', 'No incidents yet.')}</div>
              ) : (
                <div class="ty-table-scroll">
                  <table class="ty-table" style={{ fontSize: '11.5px', fontVariantNumeric: 'tabular-nums' }}>
                    <thead>
                      <tr>
                        <th>{tr('Время', 'Time')}</th>
                        <th>{tr('Триггер', 'Trigger')}</th>
                        <th>{tr('Действие', 'Action')}</th>
                        <th>{tr('Результат', 'Outcome')}</th>
                        <th>{tr('До → После', 'Before → After')}</th>
                        <th>{tr('Детали', 'Detail')}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {[...effectiveIncidents].reverse().slice(0, 30).map((inc, idx) => (
                        <tr key={asString(inc.id, String(idx))}>
                          <td style={{ whiteSpace: 'nowrap' }}>{fmtTs(asNumber(inc.timestamp ?? inc.ts, 0))}</td>
                          <td>{asString(inc.trigger, '—')}</td>
                          <td style={{ fontFamily: 'var(--mono)' }}>{asString(inc.fix_id, '—')}</td>
                          <td>{asString(inc.outcome, '—')}</td>
                          <td>{typeof inc.before_findings === 'number' && typeof inc.after_findings === 'number' ? `${inc.before_findings} → ${inc.after_findings}` : '—'}</td>
                          <td class="ty-muted">{asString(inc.detail, '')}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          )}

          {tab === 'text' && (
            <div class="ty-stack" style={{ gap: '8px' }}>
              <pre class="config-pre" style={{ maxHeight: '420px', fontSize: '12px', margin: 0 }}>{reportText || tr('Отчёт пуст', 'Empty report')}</pre>
              <div>
                <button
                  type="button"
                  class="btn btn-primary btn-sm"
                  onClick={async () => {
                    const ok = await copyText(reportText);
                    showToast(ok ? tr('Отчёт скопирован', 'Report copied') : tr('Ошибка', 'Error'), ok ? 'success' : 'warn');
                  }}
                >
                  <IconCopy size={12} />
                  {tr('Скопировать отчёт', 'Copy report')}
                </button>
              </div>
            </div>
          )}
        </>
      )}

      <ModalActions>
        <button type="button" class="btn btn-sm" onClick={() => closeModal(modalId)}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openDoctorReportModal(options?: DoctorReportModalOptions): void {
  const modalId = 'diag-doctor-report';
  openModal({
    id: modalId,
    title: tr('Диагностика Doctor', 'Doctor Repair & Self-Heal'),
    size: 'xl',
    content: <DoctorReportModalContent modalId={modalId} options={options} />,
  });
}
