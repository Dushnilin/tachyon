// @ts-nocheck
/* eslint-disable */
import {
  renderCheckIcon24,
  renderCircleAlertIcon24,
  renderCircleCheckIcon24,
  renderCircleSlashIcon24,
  renderCircleXIcon24,
  renderLoaderCircleIcon24,
  renderTriangleAlertIcon24,
  renderXIcon24,
} from '../../../../icons';
import { tr } from '../../../helpers/i18n';
import {
  IDiagnosticsChecksStoreItem,
  IDiagnosticsQuickFix,
} from '../../../services';

export type CheckQuickFixHandler = (
  fix: IDiagnosticsQuickFix,
  checkCode: string,
) => Promise<void> | void;

type IRenderCheckSectionProps = IDiagnosticsChecksStoreItem & {
  onQuickFix?: CheckQuickFixHandler;
};

const expandedCheckCards = new Set<string>();
const collapsedByUserCheckCards = new Set<string>();

export function clearExpandedCheckCards() {
  expandedCheckCards.clear();
  collapsedByUserCheckCards.clear();
}

export function expandAllCheckCards(codes: string[]) {
  collapsedByUserCheckCards.clear();
  codes.forEach((code) => expandedCheckCards.add(code));
}

export function collapseHealthyCheckCards(
  checks: IDiagnosticsChecksStoreItem[],
) {
  collapsedByUserCheckCards.clear();
  expandedCheckCards.clear();
  checks.forEach((check) => {
    if (check.state === 'error' && check.items.length > 0) {
      expandedCheckCards.add(check.code);
    }
  });
}

export function areAllCheckCardsExpanded(
  checks: IDiagnosticsChecksStoreItem[],
): boolean {
  const collapsible = checks.filter(
    (c) => c.items.length > 0 && c.state !== 'loading' && c.state !== 'skipped',
  );
  if (!collapsible.length) {
    return false;
  }
  return collapsible.every((c) => expandedCheckCards.has(c.code));
}

function shouldAutoExpandCheckCard(props: IRenderCheckSectionProps): boolean {
  if (!props.items.length || collapsedByUserCheckCards.has(props.code)) {
    return false;
  }
  return props.state === 'error';
}

function getItemSeverityRank(
  state: IRenderCheckSectionProps['items'][number]['state'],
): number {
  if (state === 'error') return 0;
  if (state === 'warning') return 1;
  if (state === 'success') return 2;
  return 3;
}

function renderCheckCountsBadge(
  props: IRenderCheckSectionProps,
): HTMLElement | null {
  if (
    !props.items.length ||
    props.state === 'loading' ||
    props.state === 'skipped'
  ) {
    return null;
  }
  const total = props.items.length;
  const okCount = props.items.filter(
    (i) => i.state === 'success' || i.state === 'info',
  ).length;
  const warnCount = props.items.filter((i) => i.state === 'warning').length;
  const errCount = props.items.filter((i) => i.state === 'error').length;

  const parts: string[] = [];
  if (errCount > 0) {
    parts.push(`FAIL ${errCount}`);
  }
  if (warnCount > 0) {
    parts.push(`WARN ${warnCount}`);
  }
  parts.push(`${okCount}/${total} OK`);

  return E(
    'span',
    {
      class: `tachyon_diagnostic_alert__counts-badge tachyon_diagnostic_alert__counts-badge--${props.state}`,
    },
    parts.join(' · '),
  );
}

function renderCheckPreview(
  props: IRenderCheckSectionProps,
): HTMLElement | null {
  if (
    !props.items.length ||
    props.state === 'loading' ||
    props.state === 'skipped'
  ) {
    return null;
  }

  const sorted = props.items
    .map((item, idx) => ({ item, idx }))
    .sort((a, b) => {
      const rankDiff =
        getItemSeverityRank(a.item.state) - getItemSeverityRank(b.item.state);
      return rankDiff !== 0 ? rankDiff : a.idx - b.idx;
    })
    .map((entry) => entry.item)
    .slice(0, 4);

  return E(
    'div',
    { class: 'tachyon_diagnostic_alert__preview' },
    sorted.map((item) =>
      E(
        'span',
        {
          class: `tachyon_diagnostic_alert__preview-chip tachyon_diagnostic_alert__preview-chip--${item.state}`,
        },
        [
          E('span', {
            class: `tachyon_diagnostic_alert__preview-dot tachyon_diagnostic_alert__preview-dot--${item.state}`,
          }),
          E(
            'span',
            { class: 'tachyon_diagnostic_alert__preview-key' },
            item.key,
          ),
          ...(item.value
            ? [
                E(
                  'span',
                  { class: 'tachyon_diagnostic_alert__preview-val' },
                  String(item.value),
                ),
              ]
            : []),
        ],
      ),
    ),
  );
}

function renderQuickFixActionButton(
  fix: IDiagnosticsQuickFix | undefined,
  checkCode: string,
  onQuickFix?: CheckQuickFixHandler,
): HTMLElement | null {
  if (!fix || !fix.id || !onQuickFix) return null;
  const btn = E(
    'button',
    {
      type: 'button',
      class:
        'btn cbi-button cbi-button-apply tachyon_diagnostic_alert__fix-btn',
      style:
        'padding:2px 8px;font-size:11px;line-height:1.4;margin-left:auto;flex-shrink:0;',
      click: (e: Event) => {
        e.stopPropagation();
        btn.disabled = true;
        Promise.resolve(onQuickFix(fix, checkCode)).finally(() => {
          btn.disabled = false;
        });
      },
    },
    fix.label || tr('Исправить', 'Fix'),
  ) as HTMLButtonElement;
  return btn;
}

function renderCheckSummary(
  code: string,
  items: IRenderCheckSectionProps['items'],
  onQuickFix?: CheckQuickFixHandler,
) {
  if (!items.length) {
    return E('div', { class: 'tachyon_diagnostic_alert__summary' });
  }

  const isExpanded = expandedCheckCards.has(code);

  const sortedItems = items
    .map((item, idx) => ({ item, idx }))
    .sort((a, b) => {
      const rankDiff =
        getItemSeverityRank(a.item.state) - getItemSeverityRank(b.item.state);
      return rankDiff !== 0 ? rankDiff : a.idx - b.idx;
    })
    .map((entry) => entry.item);

  const renderedItems = sortedItems.map((item) => {
    function getIcon() {
      const iconWrap = E('span', {
        class: 'tachyon_diagnostic_alert__summary__item__icon',
      });

      if (item.state === 'success') {
        iconWrap.appendChild(renderCheckIcon24());
      }

      if (item.state === 'warning') {
        iconWrap.appendChild(renderTriangleAlertIcon24());
      }

      if (item.state === 'error') {
        iconWrap.appendChild(renderXIcon24());
      }

      if (item.state === 'info') {
        iconWrap.appendChild(renderCircleAlertIcon24());
      }

      return iconWrap;
    }

    const rowChildren: Node[] = [
      getIcon(),
      E('b', {}, item.key),
      E('div', {}, item.value),
    ];
    if (item.state === 'error' || item.state === 'warning') {
      const fixBtn = renderQuickFixActionButton(
        item.quickFix,
        code,
        onQuickFix,
      );
      if (fixBtn) rowChildren.push(fixBtn);
    }

    return E(
      'div',
      {
        class: `tachyon_diagnostic_alert__summary__item tachyon_diagnostic_alert__summary__item--${item.state}`,
      },
      rowChildren,
    );
  });

  return E(
    'div',
    {
      class: `tachyon_diagnostic_alert__summary${
        isExpanded ? ' tachyon_diagnostic_alert__summary--expanded' : ''
      }`,
    },
    renderedItems,
  );
}

function attachCardExpandHandler(
  card: HTMLElement,
  props: IRenderCheckSectionProps,
) {
  if (
    !props.items.length ||
    props.state === 'loading' ||
    props.state === 'skipped'
  ) {
    return card;
  }

  const isExpanded = expandedCheckCards.has(props.code);
  card.classList.add('tachyon_diagnostic_alert--collapsible');
  if (isExpanded) {
    card.classList.add('tachyon_diagnostic_alert--expanded');
  }

  const contentEl = card.querySelector('.tachyon_diagnostic_alert__content');
  if (contentEl) {
    const titleEl = contentEl.querySelector('.tachyon_diagnostic_alert__title');
    const badgeEl = renderCheckCountsBadge(props);
    if (titleEl && badgeEl) {
      titleEl.appendChild(badgeEl);
    }
    if (props.state === 'error' || props.state === 'warning') {
      const cardFixBtn = renderQuickFixActionButton(
        props.quickFix,
        props.code,
        props.onQuickFix,
      );
      if (titleEl && cardFixBtn) {
        titleEl.appendChild(cardFixBtn);
      }
    }

    const previewEl = renderCheckPreview(props);
    if (previewEl) {
      contentEl.appendChild(previewEl);
    }

    const toggleHint = E(
      'span',
      { class: 'tachyon_diagnostic_alert__toggle-hint' },
      isExpanded
        ? `${tr('Скрыть таблицу проверок', 'Hide check table')} (${props.items.length}) ▴`
        : `${tr('Развернуть таблицу проверок', 'Expand check table')} (${props.items.length}) ▾`,
    );
    contentEl.appendChild(toggleHint);
  }

  card.addEventListener('click', () => {
    const summaryEl = card.querySelector('.tachyon_diagnostic_alert__summary');
    const hintEl = card.querySelector('.tachyon_diagnostic_alert__toggle-hint');
    const nextExpanded = !expandedCheckCards.has(props.code);
    if (nextExpanded) {
      expandedCheckCards.add(props.code);
      collapsedByUserCheckCards.delete(props.code);
      card.classList.add('tachyon_diagnostic_alert--expanded');
      summaryEl?.classList.add('tachyon_diagnostic_alert__summary--expanded');
      if (hintEl) {
        hintEl.textContent = `${tr('Скрыть таблицу проверок', 'Hide check table')} (${props.items.length}) ▴`;
      }
    } else {
      expandedCheckCards.delete(props.code);
      collapsedByUserCheckCards.add(props.code);
      card.classList.remove('tachyon_diagnostic_alert--expanded');
      summaryEl?.classList.remove(
        'tachyon_diagnostic_alert__summary--expanded',
      );
      if (hintEl) {
        hintEl.textContent = `${tr('Развернуть таблицу проверок', 'Expand check table')} (${props.items.length}) ▾`;
      }
    }
  });

  return card;
}

function renderLoadingState(props: IRenderCheckSectionProps) {
  const iconWrap = E('span', { class: 'tachyon_diagnostic_alert__icon' });
  iconWrap.appendChild(renderLoaderCircleIcon24());

  return E(
    'div',
    { class: 'tachyon_diagnostic_alert tachyon_diagnostic_alert--loading' },
    [
      iconWrap,
      E('div', { class: 'tachyon_diagnostic_alert__content' }, [
        E('b', { class: 'tachyon_diagnostic_alert__title' }, props.title),
        E(
          'div',
          { class: 'tachyon_diagnostic_alert__description' },
          props.description,
        ),
      ]),
      renderCheckSummary(props.code, props.items),
    ],
  );
}

function renderWarningState(props: IRenderCheckSectionProps) {
  const iconWrap = E('span', { class: 'tachyon_diagnostic_alert__icon' });
  iconWrap.appendChild(renderCircleAlertIcon24());

  return attachCardExpandHandler(
    E(
      'div',
      { class: 'tachyon_diagnostic_alert tachyon_diagnostic_alert--warning' },
      [
        iconWrap,
        E('div', { class: 'tachyon_diagnostic_alert__content' }, [
          E('b', { class: 'tachyon_diagnostic_alert__title' }, props.title),
          E(
            'div',
            { class: 'tachyon_diagnostic_alert__description' },
            props.description,
          ),
        ]),
        renderCheckSummary(props.code, props.items, props.onQuickFix),
      ],
    ),
    props,
  );
}

function renderErrorState(props: IRenderCheckSectionProps) {
  const iconWrap = E('span', { class: 'tachyon_diagnostic_alert__icon' });
  iconWrap.appendChild(renderCircleXIcon24());

  return attachCardExpandHandler(
    E(
      'div',
      { class: 'tachyon_diagnostic_alert tachyon_diagnostic_alert--error' },
      [
        iconWrap,
        E('div', { class: 'tachyon_diagnostic_alert__content' }, [
          E('b', { class: 'tachyon_diagnostic_alert__title' }, props.title),
          E(
            'div',
            { class: 'tachyon_diagnostic_alert__description' },
            props.description,
          ),
        ]),
        renderCheckSummary(props.code, props.items, props.onQuickFix),
      ],
    ),
    props,
  );
}

function renderSuccessState(props: IRenderCheckSectionProps) {
  const iconWrap = E('span', { class: 'tachyon_diagnostic_alert__icon' });
  iconWrap.appendChild(renderCircleCheckIcon24());

  return attachCardExpandHandler(
    E(
      'div',
      { class: 'tachyon_diagnostic_alert tachyon_diagnostic_alert--success' },
      [
        iconWrap,
        E('div', { class: 'tachyon_diagnostic_alert__content' }, [
          E('b', { class: 'tachyon_diagnostic_alert__title' }, props.title),
          E(
            'div',
            { class: 'tachyon_diagnostic_alert__description' },
            props.description,
          ),
        ]),
        renderCheckSummary(props.code, props.items),
      ],
    ),
    props,
  );
}

function renderSkippedState(props: IRenderCheckSectionProps) {
  const iconWrap = E('span', { class: 'tachyon_diagnostic_alert__icon' });
  iconWrap.appendChild(renderCircleSlashIcon24());

  return E(
    'div',
    { class: 'tachyon_diagnostic_alert tachyon_diagnostic_alert--skipped' },
    [
      iconWrap,
      E('div', { class: 'tachyon_diagnostic_alert__content' }, [
        E('b', { class: 'tachyon_diagnostic_alert__title' }, props.title),
        E(
          'div',
          { class: 'tachyon_diagnostic_alert__description' },
          props.description,
        ),
      ]),
      renderCheckSummary(props.code, props.items),
    ],
  );
}

export function renderCheckSection(props: IRenderCheckSectionProps) {
  if (props.state === 'loading') {
    return renderLoadingState(props);
  }

  if (shouldAutoExpandCheckCard(props)) {
    expandedCheckCards.add(props.code);
  }

  if (props.state === 'warning') {
    return renderWarningState(props);
  }

  if (props.state === 'error') {
    return renderErrorState(props);
  }

  if (props.state === 'success') {
    return renderSuccessState(props);
  }

  if (props.state === 'skipped') {
    return renderSkippedState(props);
  }

  return E('div', {}, _('Not implement yet'));
}
