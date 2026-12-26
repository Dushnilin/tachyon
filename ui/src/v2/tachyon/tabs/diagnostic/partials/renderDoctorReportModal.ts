// @ts-nocheck
/* eslint-disable */
import { renderButton } from '../../../../partials';
import { copyToClipboard } from '../../../../helpers/copyToClipboard';
import { showToast } from '../../../../helpers/showToast';
import { tr } from '../../../helpers/i18n';
import { isFixApplicableOnPlatform } from '../../../helpers/platformInfo';
import { executeQuickFix, formatFixLabel } from '../quickFixClient';

export interface DoctorFindingPayload {
  id: string;
  severity: string;
  subsystem: string;
  title: string;
  detail: string;
  quick_fix_id?: string;
  quick_fix_label?: string;
  root_cause?: boolean;
  suppressed_by?: string | null;
}

export interface DoctorPipelineNode {
  id?: string;
  name?: string;
  label?: string;
  status: string;
  root_cause?: boolean;
}

export interface DoctorIncidentItem {
  id?: string;
  timestamp?: number;
  subsystem?: string;
  root_cause?: string;
  fix_id?: string;
  outcome?: string;
  detail?: string;
  trigger?: string;
  before_findings?: number;
  after_findings?: number;
  duration_ms?: number;
}

export interface DoctorSelfHealStatus {
  enabled?: boolean;
  mode?: string;
  watchdog_state?: string;
  last_action?: string;
  last_action_ts?: number;
  emergency_bypass_active?: boolean;
  emergency_bypass_reason?: string;
  flash_writes_1h?: number;
  actions_10m?: number;
  active_backoffs?: Array<{
    action: string;
    failures?: number;
    remaining_secs?: number;
  }>;
}

export interface DoctorSkippedFix {
  fix_id: string;
  label?: string;
  risk_tier?: string;
  finding_id?: string;
  finding_title?: string;
  reason?: string;
}

export interface DoctorReportModalData {
  summary?: string;
  healthy?: boolean;
  checks_passed?: number;
  checks_total?: number;
  report: string;
  issues: number;
  fixed: number;
  findings?: DoctorFindingPayload[];
  pipeline_nodes?: DoctorPipelineNode[];
  fix_results?: Array<Record<string, unknown>>;
  skipped_needs_confirmation?: DoctorSkippedFix[];
  advisory_only?: Array<{
    finding_id?: string;
    severity?: string;
    title?: string;
    detail?: string;
  }>;
  self_heal_status?: DoctorSelfHealStatus;
  incidents?: DoctorIncidentItem[];
  fixes_catalog?: Array<{
    id: string;
    risk_tier?: string;
    label?: string;
  }>;
}

export interface RenderDoctorReportModalOptions {
  data: DoctorReportModalData;
  onRunDoctor: (opts?: {
    fix?: boolean;
    allowConfig?: boolean;
  }) => Promise<void>;
  onResetBackoff?: () => Promise<void>;
  onRefreshServices?: () => Promise<void>;
}

function getUi(): {
  showModal?: (title: string, children: HTMLElement | Node[]) => void;
  hideModal?: () => void;
} | null {
  if (typeof ui !== 'undefined' && ui) return ui;
  if (
    typeof globalThis !== 'undefined' &&
    (globalThis as Record<string, unknown>).ui
  ) {
    return (globalThis as Record<string, unknown>).ui as {
      showModal?: (title: string, children: HTMLElement | Node[]) => void;
      hideModal?: () => void;
    };
  }
  return null;
}

function formatTs(ts?: number): string {
  if (!ts || !Number.isFinite(ts) || ts <= 0) return '-';
  try {
    return new Date(ts * 1000).toLocaleString();
  } catch (_e) {
    return String(ts);
  }
}

function riskBadgeColor(risk: string): string {
  if (risk === 'config_change') return '#d97706';
  if (risk === 'disruptive') return '#2563eb';
  if (risk === 'advisory') return '#6b7280';
  return '#16a34a';
}

function riskLabel(risk: string): string {
  if (risk === 'config_change') return tr('Изменение конфига', 'Config change');
  if (risk === 'disruptive') return tr('С перезапуском', 'Disruptive');
  if (risk === 'advisory') return tr('Рекомендация', 'Advisory');
  return tr('Безопасно', 'Safe');
}

export function renderDoctorReportModal(
  options: RenderDoctorReportModalOptions,
) {
  const { data } = options;
  const uiObj = getUi();
  const findings = Array.isArray(data.findings) ? data.findings : [];
  const activeFindings = findings.filter((f) => !f.suppressed_by);
  const suppressedFindings = findings.filter((f) => Boolean(f.suppressed_by));
  const pipeline = Array.isArray(data.pipeline_nodes)
    ? data.pipeline_nodes
    : [];
  const skipped = Array.isArray(data.skipped_needs_confirmation)
    ? data.skipped_needs_confirmation
    : [];
  const incidents = Array.isArray(data.incidents) ? data.incidents : [];
  const catalog = Array.isArray(data.fixes_catalog) ? data.fixes_catalog : [];
  const catalogRisk = new Map<string, string>();
  for (const item of catalog) {
    if (item && item.id) {
      catalogRisk.set(item.id, item.risk_tier || 'safe');
    }
  }

  let activeTab: 'diag' | 'journal' | 'text' = 'diag';
  let suppressedExpanded = false;
  let busyBatch = false;

  const root = E('div', {
    class: 'tachyon-doctor-modal',
    style: 'display:flex;flex-direction:column;gap:12px;',
  });

  const getRiskForFix = (fixId: string): string => {
    const base = fixId.split(':')[0];
    return catalogRisk.get(fixId) || catalogRisk.get(base) || 'safe';
  };

  const renderTabs = () => {
    const tabs: Array<{ id: 'diag' | 'journal' | 'text'; label: string }> = [
      {
        id: 'diag',
        label: tr('Диагностика', 'Diagnostics'),
      },
      {
        id: 'journal',
        label: `${tr('Журнал самовосстановления', 'Self-heal journal')} (${incidents.length})`,
      },
      {
        id: 'text',
        label: tr('Текстовый отчёт', 'Text report'),
      },
    ];
    return E(
      'div',
      {
        style:
          'display:flex;gap:6px;flex-wrap:wrap;border-bottom:1px solid var(--border-color, rgba(128,128,128,0.25));padding-bottom:8px;',
      },
      tabs.map((tab) =>
        E(
          'button',
          {
            type: 'button',
            class:
              activeTab === tab.id
                ? 'btn cbi-button cbi-button-apply'
                : 'btn cbi-button cbi-button-neutral',
            click: () => {
              activeTab = tab.id;
              rerender();
            },
          },
          tab.label,
        ),
      ),
    );
  };

  const renderSummaryBanner = () => {
    const hasCrit = activeFindings.some((f) => f.severity === 'critical');
    const cls = hasCrit
      ? 'alert-message error'
      : activeFindings.length > 0
        ? 'alert-message warning'
        : 'alert-message success';
    const passed = data.checks_passed ?? 0;
    const total = data.checks_total ?? 0;
    const scoreStr = total > 0 ? `${passed}/${total}` : '';
    const title =
      data.summary ||
      (activeFindings.length === 0
        ? tr('Проблем не обнаружено', 'No issues found')
        : `${tr('Обнаружено проблем', 'Issues found')}: ${activeFindings.length}`);
    const sh = data.self_heal_status;
    const shMeta = sh
      ? `Watchdog: ${sh.enabled ? tr('вкл', 'on') : tr('выкл', 'off')} | ${tr('режим', 'mode')}: ${sh.mode || 'safe_auto'} | ${tr('действий/10м', 'actions/10m')}: ${sh.actions_10m ?? 0} | flash/1h: ${sh.flash_writes_1h ?? 0}`
      : '';

    const children: Node[] = [
      E(
        'div',
        {
          style:
            'font-weight:600;display:flex;justify-content:space-between;gap:8px;flex-wrap:wrap;',
        },
        [
          E('span', {}, title),
          scoreStr
            ? E(
                'span',
                { style: 'font-variant-numeric:tabular-nums;opacity:0.85;' },
                scoreStr,
              )
            : E('span', {}, ''),
        ],
      ),
    ];
    if (shMeta) {
      children.push(
        E(
          'div',
          { style: 'font-size:12px;margin-top:4px;opacity:0.85;' },
          shMeta,
        ),
      );
    }
    if (sh?.emergency_bypass_active) {
      children.push(
        E(
          'div',
          {
            style:
              'font-size:12px;margin-top:6px;padding:6px 8px;border-radius:4px;border:1px solid #d97706;font-weight:600;',
          },
          `${tr('Активен аварийный прямой обход', 'Emergency direct bypass is active')}: ${sh.emergency_bypass_reason || ''}`,
        ),
      );
    }
    return E(
      'div',
      { class: cls, style: 'margin:0;padding:10px 12px;' },
      children,
    );
  };

  const renderPipeline = () => {
    if (!pipeline.length) return E('div', { style: 'display:none;' });
    return E(
      'div',
      { style: 'display:flex;gap:6px;flex-wrap:wrap;align-items:center;' },
      pipeline.map((node) => {
        const st = String(node.status || 'ok').toLowerCase();
        const border =
          st === 'err' || st === 'fail'
            ? '#dc2626'
            : st === 'warn'
              ? '#d97706'
              : st === 'suppressed'
                ? '#6b7280'
                : '#16a34a';
        return E(
          'span',
          {
            style: `font-size:11px;padding:2px 8px;border-radius:4px;border:1px solid ${border};font-variant-numeric:tabular-nums;`,
          },
          `${node.label || node.name || node.id || ''}: ${st.toUpperCase()}`,
        );
      }),
    );
  };

  const renderBatchActions = () => {
    const safeBtn = renderButton({
      classNames: ['cbi-button-apply'],
      text: tr('Исправить все безопасные', 'Fix all safe'),
      disabled: busyBatch,
      onClick: async () => {
        if (busyBatch) return;
        busyBatch = true;
        rerender();
        try {
          await options.onRunDoctor({ fix: true, allowConfig: false });
          await options.onRefreshServices?.();
        } finally {
          busyBatch = false;
        }
      },
    });
    const btns: Node[] = [safeBtn];
    if (skipped.length > 0) {
      btns.push(
        renderButton({
          classNames: ['cbi-button-action'],
          text: `${tr('Применить изменения конфига', 'Apply config changes')} (${skipped.length})`,
          disabled: busyBatch,
          onClick: async () => {
            if (busyBatch) return;
            const list = skipped.map((s) => s.label || s.fix_id).join(', ');
            const ok =
              typeof window !== 'undefined' &&
              typeof window.confirm === 'function'
                ? window.confirm(
                    tr(
                      `Будут применены изменения конфигурации: ${list}. Продолжить?`,
                      `Config changes will be applied: ${list}. Continue?`,
                    ),
                  )
                : true;
            if (!ok) return;
            busyBatch = true;
            rerender();
            try {
              await options.onRunDoctor({ fix: true, allowConfig: true });
              await options.onRefreshServices?.();
            } finally {
              busyBatch = false;
            }
          },
        }),
      );
    }
    btns.push(
      renderButton({
        classNames: ['cbi-button-neutral'],
        text: tr('Пересканировать', 'Re-scan'),
        disabled: busyBatch,
        onClick: async () => {
          if (busyBatch) return;
          busyBatch = true;
          rerender();
          try {
            await options.onRunDoctor({ fix: false });
          } finally {
            busyBatch = false;
          }
        },
      }),
    );
    return E('div', { style: 'display:flex;gap:8px;flex-wrap:wrap;' }, btns);
  };

  const renderFindingRow = (f: DoctorFindingPayload, allowAction: boolean) => {
    const fid = (f.quick_fix_id || '').trim();
    const risk = fid ? getRiskForFix(fid) : 'advisory';
    const applicable =
      Boolean(fid) && risk !== 'advisory' && isFixApplicableOnPlatform(fid);
    const label = f.quick_fix_label || formatFixLabel(fid);
    const sevBorder =
      f.severity === 'critical'
        ? '#dc2626'
        : f.severity === 'warning'
          ? '#d97706'
          : '#6b7280';

    const statusLine = E('div', {
      style: 'font-size:11px;margin-top:4px;opacity:0.85;display:none;',
    });

    const controls: Node[] = [];
    if (allowAction && applicable) {
      let running = false;
      const runFix = async (force: boolean) => {
        if (running) return;
        running = true;
        fixBtn.disabled = true;
        const origText = fixBtn.textContent;
        fixBtn.textContent = tr('Выполняется...', 'Applying...');
        try {
          const res = await executeQuickFix(fid, {
            label,
            riskTier: risk,
            force,
            skipConfirm: force,
          });
          statusLine.style.display = '';
          const delta =
            res.beforeFindings !== res.afterFindings
              ? ` (${res.beforeFindings} -> ${res.afterFindings})`
              : '';
          statusLine.textContent = `${res.ok ? 'OK' : res.cooldownBlocked ? 'COOLDOWN' : res.rolledBack ? 'ROLLBACK' : 'FAIL'}${delta}: ${res.message}`;
          if (res.cooldownBlocked) {
            const retryBtn = renderButton({
              classNames: ['cbi-button-action'],
              text: tr('Повторить принудительно', 'Force retry'),
              onClick: () => {
                void runFix(true);
              },
            });
            controls.push(retryBtn);
          } else if (res.ok) {
            await options.onRefreshServices?.();
            await options.onRunDoctor({ fix: false });
          }
        } finally {
          running = false;
          fixBtn.disabled = false;
          fixBtn.textContent = origText;
        }
      };
      const fixBtn = renderButton({
        classNames:
          risk === 'config_change'
            ? ['cbi-button-action']
            : ['cbi-button-apply'],
        text: tr('Исправить', 'Fix'),
        onClick: () => {
          void runFix(false);
        },
      }) as HTMLButtonElement;
      controls.push(fixBtn);
    }

    return E(
      'div',
      {
        style: `border:1px solid var(--border-color, rgba(128,128,128,0.25));border-left:3px solid ${sevBorder};border-radius:4px;padding:8px 10px;display:flex;justify-content:space-between;gap:10px;align-items:flex-start;flex-wrap:wrap;`,
      },
      [
        E('div', { style: 'flex:1;min-width:220px;' }, [
          E(
            'div',
            {
              style: 'display:flex;gap:6px;align-items:center;flex-wrap:wrap;',
            },
            [
              E('b', { style: 'font-size:13px;' }, f.title || f.id),
              E(
                'span',
                {
                  style: `font-size:10px;padding:1px 6px;border-radius:4px;border:1px solid ${riskBadgeColor(risk)};`,
                },
                riskLabel(risk),
              ),
              f.root_cause
                ? E(
                    'span',
                    {
                      style:
                        'font-size:10px;padding:1px 6px;border-radius:4px;border:1px solid #dc2626;',
                    },
                    tr('Первопричина', 'Root cause'),
                  )
                : E('span', {}, ''),
            ],
          ),
          f.detail
            ? E(
                'div',
                { style: 'font-size:12px;margin-top:4px;opacity:0.85;' },
                f.detail,
              )
            : E('div', {}, ''),
          f.suppressed_by
            ? E(
                'div',
                { style: 'font-size:11px;margin-top:3px;opacity:0.7;' },
                `${tr('Подавлено причиной', 'Suppressed by')}: ${f.suppressed_by}`,
              )
            : E('div', {}, ''),
          statusLine,
        ]),
        E(
          'div',
          { style: 'display:flex;gap:6px;align-items:center;' },
          controls,
        ),
      ],
    );
  };

  const renderDiagTab = () => {
    const sections: Node[] = [
      renderSummaryBanner(),
      renderPipeline(),
      renderBatchActions(),
    ];
    if (activeFindings.length > 0) {
      sections.push(
        E(
          'div',
          { style: 'display:flex;flex-direction:column;gap:8px;' },
          activeFindings.map((f) => renderFindingRow(f, true)),
        ),
      );
    } else {
      sections.push(
        E(
          'div',
          {
            class: 'alert-message success',
            style: 'margin:0;padding:8px 10px;',
          },
          tr(
            'Активных неисправностей не найдено.',
            'No active issues detected.',
          ),
        ),
      );
    }

    if (suppressedFindings.length > 0) {
      const toggleBtn = renderButton({
        classNames: ['cbi-button-neutral'],
        text: suppressedExpanded
          ? `${tr('Скрыть вторичные симптомы', 'Hide secondary symptoms')} (${suppressedFindings.length})`
          : `${tr('Показать вторичные симптомы', 'Show secondary symptoms')} (${suppressedFindings.length})`,
        onClick: () => {
          suppressedExpanded = !suppressedExpanded;
          rerender();
        },
      });
      sections.push(toggleBtn);
      if (suppressedExpanded) {
        sections.push(
          E(
            'div',
            {
              style: 'display:flex;flex-direction:column;gap:6px;opacity:0.8;',
            },
            suppressedFindings.map((f) => renderFindingRow(f, false)),
          ),
        );
      }
    }

    return E(
      'div',
      {
        style:
          'display:flex;flex-direction:column;gap:10px;max-height:60vh;overflow-y:auto;',
      },
      sections,
    );
  };

  const renderJournalTab = () => {
    const backoffs = data.self_heal_status?.active_backoffs || [];
    const headerRow = E(
      'div',
      {
        style:
          'display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap;',
      },
      [
        E(
          'span',
          { style: 'font-size:12px;opacity:0.85;' },
          `${tr('Активных задержек', 'Active backoffs')}: ${backoffs.length}`,
        ),
        options.onResetBackoff
          ? renderButton({
              classNames: ['cbi-button-neutral'],
              text: tr('Сбросить задержки', 'Reset backoff'),
              onClick: async () => {
                await options.onResetBackoff?.();
                await options.onRunDoctor({ fix: false });
              },
            })
          : E('span', {}, ''),
      ],
    );

    const nodes: Node[] = [headerRow];
    if (backoffs.length > 0) {
      nodes.push(
        E(
          'div',
          { style: 'font-size:12px;display:flex;gap:6px;flex-wrap:wrap;' },
          backoffs.map((b) =>
            E(
              'span',
              {
                style:
                  'padding:2px 8px;border-radius:4px;border:1px solid var(--border-color, rgba(128,128,128,0.3));font-variant-numeric:tabular-nums;',
              },
              `${b.action} (${b.remaining_secs ?? 0}s)`,
            ),
          ),
        ),
      );
    }

    if (incidents.length === 0) {
      nodes.push(
        E(
          'div',
          {
            class: 'alert-message notice',
            style: 'margin:0;padding:8px 10px;',
          },
          tr(
            'Записей самовосстановления пока нет.',
            'No self-healing incidents recorded yet.',
          ),
        ),
      );
    } else {
      const rows = [...incidents]
        .reverse()
        .slice(0, 20)
        .map((inc) =>
          E('tr', {}, [
            E(
              'td',
              { style: 'font-size:11px;white-space:nowrap;' },
              formatTs(inc.timestamp),
            ),
            E('td', { style: 'font-size:11px;' }, inc.trigger || '-'),
            E(
              'td',
              { style: 'font-size:11px;font-family:monospace;' },
              inc.fix_id || '-',
            ),
            E('td', { style: 'font-size:11px;' }, inc.outcome || '-'),
            E(
              'td',
              { style: 'font-size:11px;font-variant-numeric:tabular-nums;' },
              typeof inc.before_findings === 'number' &&
                typeof inc.after_findings === 'number'
                ? `${inc.before_findings} -> ${inc.after_findings}`
                : '-',
            ),
            E('td', { style: 'font-size:11px;' }, inc.detail || ''),
          ]),
        );
      nodes.push(
        E('table', { class: 'table', style: 'width:100%;font-size:11px;' }, [
          E('thead', {}, [
            E('tr', {}, [
              E('th', {}, tr('Время', 'Time')),
              E('th', {}, tr('Триггер', 'Trigger')),
              E('th', {}, tr('Действие', 'Action')),
              E('th', {}, tr('Результат', 'Outcome')),
              E('th', {}, tr('До -> После', 'Before -> After')),
              E('th', {}, tr('Детали', 'Detail')),
            ]),
          ]),
          E('tbody', {}, rows),
        ]),
      );
    }

    return E(
      'div',
      {
        style:
          'display:flex;flex-direction:column;gap:10px;max-height:60vh;overflow-y:auto;',
      },
      nodes,
    );
  };

  const renderTextTab = () =>
    E('div', { style: 'display:flex;flex-direction:column;gap:8px;' }, [
      E(
        'pre',
        {
          style:
            'max-height:55vh;overflow:auto;padding:10px;border-radius:4px;font-size:12px;white-space:pre-wrap;border:1px solid var(--border-color, rgba(128,128,128,0.25));',
        },
        data.report || '',
      ),
      E('div', { style: 'display:flex;gap:8px;' }, [
        renderButton({
          classNames: ['cbi-button-action'],
          text: tr('Копировать отчёт', 'Copy report'),
          onClick: () => {
            copyToClipboard(data.report || '');
            showToast(tr('Отчёт скопирован', 'Report copied'), 'success');
          },
        }),
      ]),
    ]);

  const rerender = () => {
    const content =
      activeTab === 'diag'
        ? renderDiagTab()
        : activeTab === 'journal'
          ? renderJournalTab()
          : renderTextTab();
    const footer = E(
      'div',
      {
        style: 'display:flex;justify-content:flex-end;gap:8px;padding-top:6px;',
      },
      [
        renderButton({
          classNames: ['cbi-button-neutral'],
          text: _('Close'),
          onClick: () => uiObj?.hideModal?.(),
        }),
      ],
    );
    root.replaceChildren(renderTabs(), content, footer);
  };

  rerender();
  const title =
    activeFindings.length > 0
      ? `${tr('Диагностика Doctor', 'Doctor repair')} — ${activeFindings.length} ${tr('проблем', 'issues')}`
      : `${tr('Диагностика Doctor', 'Doctor repair')} — ${tr('Проблем не обнаружено', 'No issues found')}`;
  uiObj?.showModal?.(title, [root]);
}
