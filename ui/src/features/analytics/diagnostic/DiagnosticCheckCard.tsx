import { IconCheck, IconCircleSlash, IconClose, IconWarning, IconWrench } from '../../../components/Icons';
import { tr } from '../../../i18n';
import type { DiagnosticCheckCardModel } from './diagnosticsModalState';

export function checkStateRank(s: 'ok' | 'warn' | 'error' | 'info'): number {
  return s === 'error' ? 0 : s === 'warn' ? 1 : s === 'ok' ? 2 : 3;
}

export function checkCardMod(s: DiagnosticCheckCardModel['status']): string {
  return s === 'ok' ? 'success' : s === 'warn' ? 'warning' : s === 'error' ? 'error' : 'skipped';
}

export function DiagnosticCheckCard({
  item,
  isOpen,
  running,
  fixing,
  onToggle,
  onQuickFix,
}: {
  item: DiagnosticCheckCardModel;
  isOpen: boolean;
  running?: boolean;
  fixing?: boolean;
  onToggle: (hasItems: boolean) => void;
  onQuickFix?: (fixId: string, label?: string, riskTier?: string) => void;
}) {
  const isIdle = item.status === 'idle';
  const isSkipped = item.status === 'skipped';
  const hasItems = !isIdle && !isSkipped && item.items.length > 0;
  const mod = checkCardMod(item.status);
  const okCount = item.items.filter((i) => i.state === 'ok' || i.state === 'info').length;
  const warnCount = item.items.filter((i) => i.state === 'warn').length;
  const errCount = item.items.filter((i) => i.state === 'error').length;
  const pill = isIdle
    ? running
      ? '…'
      : '—'
    : [
        ...(errCount > 0 ? [`FAIL ${errCount}`] : []),
        ...(warnCount > 0 ? [`WARN ${warnCount}`] : []),
        `${okCount}/${item.items.length} OK`,
      ].join(' · ');
  const sorted = hasItems ? [...item.items].sort((a, b) => checkStateRank(a.state) - checkStateRank(b.state)) : [];
  const desc = isIdle && running ? tr('Проверяем, пожалуйста подождите', 'Checking, please wait') : item.detail;

  return (
    <div
      class={`tachyon_diagnostic_alert tachyon_diagnostic_alert--${mod}${hasItems ? ' tachyon_diagnostic_alert--collapsible' : ''}${isOpen && hasItems ? ' tachyon_diagnostic_alert--expanded' : ''}`}
      onClick={() => onToggle(hasItems)}
    >
      <span class="tachyon_diagnostic_alert__icon">
        {item.status === 'ok' ? (
          <IconCheck size={13} />
        ) : item.status === 'warn' ? (
          <IconWarning size={13} />
        ) : item.status === 'error' ? (
          <IconClose size={13} />
        ) : (
          <IconCircleSlash size={13} />
        )}
      </span>
      <div class="tachyon_diagnostic_alert__content">
        <b class="tachyon_diagnostic_alert__title">
          <span>{item.label}</span>
          {(hasItems || isIdle) && (
            <span class={`tachyon_diagnostic_alert__counts-badge tachyon_diagnostic_alert__counts-badge--${isIdle ? 'idle' : mod}`}>
              {pill}
            </span>
          )}
          {item.quickFix && (item.status === 'error' || item.status === 'warn') && onQuickFix && (
            <button
              type="button"
              class="btn tachyon_diagnostic_alert__fix-btn"
              data-check-quickfix={item.quickFix.id}
              disabled={fixing}
              onClick={(e) => {
                e.stopPropagation();
                onQuickFix(item.quickFix!.id, item.quickFix!.label, item.quickFix!.riskTier ?? 'safe');
              }}
            >
              <IconWrench size={12} />
              {fixing ? '...' : item.quickFix.label}
            </button>
          )}
        </b>
        <div class="tachyon_diagnostic_alert__description">{desc}</div>
        {hasItems && (
          <>
            <div class="tachyon_diagnostic_alert__preview">
              {sorted.slice(0, 4).map((sub, idx) => {
                const sm = sub.state === 'error' ? 'error' : sub.state === 'warn' ? 'warning' : sub.state === 'info' ? 'info' : 'ok';
                return (
                  <span key={`${sub.key}-${idx}`} class={`tachyon_diagnostic_alert__preview-chip tachyon_diagnostic_alert__preview-chip--${sm}`}>
                    <span class={`tachyon_diagnostic_alert__preview-dot tachyon_diagnostic_alert__preview-dot--${sm}`} />
                    <span class="tachyon_diagnostic_alert__preview-key">{sub.key}</span>
                    {sub.value && <span class="tachyon_diagnostic_alert__preview-val">{sub.value}</span>}
                  </span>
                );
              })}
            </div>
            <span class="tachyon_diagnostic_alert__toggle-hint">
              {isOpen
                ? `${tr('Скрыть таблицу проверок', 'Hide check table')} (${item.items.length}) ▴`
                : `${tr('Развернуть таблицу проверок', 'Expand check table')} (${item.items.length}) ▾`}
            </span>
          </>
        )}
      </div>
      {isOpen && hasItems && (
        <div class="tachyon_diagnostic_alert__summary tachyon_diagnostic_alert__summary--expanded">
          {sorted.map((sub, idx) => {
            const rm = sub.state === 'warn' ? 'warning' : sub.state === 'ok' ? 'success' : sub.state;
            return (
              <div key={`${sub.key}-r-${idx}`} class={`tachyon_diagnostic_alert__summary__item tachyon_diagnostic_alert__summary__item--${rm}`}>
                <span class="tachyon_diagnostic_alert__summary__item__icon">
                  {sub.state === 'ok' ? <IconCheck size={12} /> : sub.state === 'warn' ? <IconWarning size={12} /> : <IconClose size={12} />}
                </span>
                <b>{sub.key}</b>
                <div>{sub.value || '—'}</div>
                {(sub.state === 'error' || sub.state === 'warn') && sub.quickFixId && onQuickFix && (
                  <button
                    type="button"
                    class="btn tachyon_diagnostic_alert__fix-btn"
                    data-check-quickfix={sub.quickFixId}
                    disabled={fixing}
                    onClick={(e) => {
                      e.stopPropagation();
                      onQuickFix(sub.quickFixId!, sub.quickFixLabel || tr('Исправить', 'Fix'), 'safe');
                    }}
                  >
                    <IconWrench size={12} />
                    {fixing ? '...' : sub.quickFixLabel || tr('Исправить', 'Fix')}
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
