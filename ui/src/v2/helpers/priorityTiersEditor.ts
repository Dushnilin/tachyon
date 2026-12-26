// @ts-nocheck
/* eslint-disable */
/* eslint-disable @typescript-eslint/no-explicit-any */
import { svgEl } from '../helpers';
import {
  renderChevronDownIcon,
  renderChevronUpIcon,
  renderXIcon,
} from '../icons';
import { tr } from '../tachyon/helpers/i18n';
import {
  attachSearchableCheckboxMultiSelect,
  AttachedDynamicListHandle,
  AttachSearchableMultiSelectOptions,
  MultiSelectChoice,
  normalizeMultiSelectChoices,
} from './searchableCheckboxMultiSelect';

export type PriorityTierKind =
  | 'server'
  | 'source'
  | 'group'
  | 'balancer'
  | 'direct'
  | 'other';

export interface PriorityTierDescriptor {
  value: string;
  kind: PriorityTierKind;
  kindLabel: string;
  title: string;
  fullLabel: string;
  hasDistinctId: boolean;
}

const PRIORITY_TIERS_STYLE_ID = 'tachyon-priority-tiers-styles';

const PRIORITY_TIERS_STYLES = `
.tachyon-dynlist-has-priority-tiers > .item,
.tachyon-dynlist-has-priority-tiers > .add-item,
.tachyon-dynlist-has-priority-tiers > .cbi-dropdown {
  display: none !important;
}
.tachyon-prio {
  margin-top: 6px;
  display: flex;
  flex-direction: column;
  gap: 5px;
  width: 100%;
  min-width: 0;
  max-width: 100%;
  box-sizing: border-box;
}
.tachyon-prio__caption {
  padding: 0 2px;
  font-size: 11.5px;
  line-height: 1.35;
  color: var(--text3, var(--text2, #888));
}
.tachyon-prio__caption[hidden] {
  display: none !important;
}
.tachyon-prio__list {
  display: block;
  max-height: 300px;
  overflow-y: auto;
  padding: 0;
  margin: 0;
  list-style: none;
  border-radius: var(--r-btn, 8px);
  border: 1px solid var(--border, rgba(128, 128, 128, 0.22));
  background: var(--surface, transparent);
  box-sizing: border-box;
}
.tachyon-prio__list:has(.tachyon-prio__empty) {
  border-style: dashed;
  background: transparent;
}
.tachyon-prio__empty {
  padding: 10px 12px;
  color: var(--text2, var(--text-color-medium, #888));
  font-size: 12px;
  line-height: 1.4;
}
.tachyon-prio__item {
  position: relative;
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  min-height: 36px;
  border: 0;
  border-bottom: 1px solid var(--border, rgba(128, 128, 128, 0.14));
  color: var(--text, inherit);
  box-sizing: border-box;
  transition: background-color 0.12s ease, opacity 0.12s ease;
}
.tachyon-prio__item:last-child {
  border-bottom: 0;
}
.tachyon-prio__item:hover {
  background: var(--hover, color-mix(in srgb, var(--text, currentColor) 4%, transparent));
}
.tachyon-prio__item:focus-visible {
  outline: 2px solid var(--accent, #0a84ff);
  outline-offset: -2px;
}
.tachyon-prio__item.is-primary {
  box-shadow: inset 2px 0 0 var(--accent, #0a84ff);
  background: color-mix(in srgb, var(--accent, #0a84ff) 4%, transparent);
}
.tachyon-prio__item.is-primary:hover {
  background: color-mix(in srgb, var(--accent, #0a84ff) 7%, transparent);
}
.tachyon-prio__item.is-dragging {
  opacity: 0.45;
}
.tachyon-prio__item.is-drop-before {
  box-shadow: inset 0 2px 0 0 var(--accent, #0a84ff);
}
.tachyon-prio__item.is-drop-after {
  box-shadow: inset 0 -2px 0 0 var(--accent, #0a84ff);
}
.tachyon-prio__lead {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}
.tachyon-prio__drag {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 22px;
  color: var(--text3, var(--text2, #888));
  opacity: 0.55;
  cursor: grab;
  user-select: none;
  flex-shrink: 0;
  transition: opacity 0.12s ease;
}
.tachyon-prio__item:hover .tachyon-prio__drag {
  opacity: 0.9;
}
.tachyon-prio__drag:active {
  cursor: grabbing;
}
.tachyon-prio__item.is-disabled .tachyon-prio__drag {
  display: none;
}
.tachyon-prio__rank {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 20px;
  height: 20px;
  padding: 0 4px;
  border-radius: 5px;
  color: var(--text3, var(--text2, #888));
  font-size: 11.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  box-sizing: border-box;
}
.tachyon-prio__item.is-primary .tachyon-prio__rank {
  background: color-mix(in srgb, var(--accent, #0a84ff) 12%, transparent);
  color: var(--accent, #0a84ff);
  font-weight: 700;
}
.tachyon-prio__content {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.tachyon-prio__main {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.tachyon-prio__title-btn {
  flex: 1 1 auto;
  min-width: 0;
  padding: 2px 0;
  border: 0;
  background: transparent;
  color: var(--text, inherit);
  font-size: 13px;
  font-weight: 500;
  line-height: 1.35;
  text-align: left;
  cursor: pointer;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.tachyon-prio__title-btn:focus-visible {
  outline: 2px solid var(--accent, #0a84ff);
  outline-offset: 2px;
  border-radius: 3px;
}
.tachyon-prio__item.is-primary .tachyon-prio__title-btn {
  font-weight: 600;
}
.tachyon-prio__item.is-expanded .tachyon-prio__main {
  flex-wrap: wrap;
  align-items: flex-start;
}
.tachyon-prio__item.is-expanded .tachyon-prio__title-btn {
  flex: 1 1 100%;
  white-space: normal;
  word-break: break-word;
  overflow-wrap: anywhere;
  overflow: visible;
  text-overflow: clip;
}
.tachyon-prio__badges {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}
.tachyon-prio__primary-badge,
.tachyon-prio__type-badge {
  display: inline-flex;
  align-items: center;
  height: 18px;
  padding: 0 6px;
  border: 0;
  border-radius: 4px;
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1;
  white-space: nowrap;
  box-sizing: border-box;
}
.tachyon-prio__primary-badge {
  background: color-mix(in srgb, var(--accent, #0a84ff) 11%, transparent);
  color: var(--accent, #0a84ff);
  font-weight: 600;
}
.tachyon-prio__type-badge {
  background: color-mix(in srgb, var(--text, currentColor) 6%, transparent);
  color: var(--text2, var(--text-color-medium, #888));
}
.tachyon-prio__type-badge.is-source {
  background: color-mix(in srgb, var(--success, #30d158) 10%, transparent);
  color: color-mix(in srgb, var(--success, #30d158) 65%, var(--text2, currentColor));
}
.tachyon-prio__type-badge.is-direct {
  background: color-mix(in srgb, var(--warn, #ff9f0a) 11%, transparent);
  color: color-mix(in srgb, var(--warn, #ff9f0a) 72%, var(--text2, currentColor));
}
.tachyon-prio__submeta {
  display: none;
  font-size: 11px;
  line-height: 1.35;
  color: var(--text3, var(--text2, #888));
  overflow-wrap: anywhere;
  word-break: break-word;
}
.tachyon-prio__item.is-expanded .tachyon-prio__submeta {
  display: block;
}
.tachyon-prio__actions {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}
.tachyon-prio__btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border-radius: var(--r-xs, 6px);
  border: 1px solid transparent;
  background: transparent;
  color: var(--text2, var(--text-color-medium, #888));
  cursor: pointer;
  box-shadow: none;
  box-sizing: border-box;
  transition: background-color 0.12s ease, color 0.12s ease;
}
.tachyon-prio__btn svg {
  display: block;
  width: 14px;
  height: 14px;
  stroke-width: 1.75;
  pointer-events: none;
}
.tachyon-prio__btn:hover:not(:disabled) {
  background: var(--hover, color-mix(in srgb, var(--text, currentColor) 8%, transparent));
  color: var(--text, inherit);
}
.tachyon-prio__btn--remove:hover:not(:disabled) {
  background: color-mix(in srgb, var(--danger, #ff453a) 12%, transparent);
  color: var(--danger, #ff453a);
}
.tachyon-prio__btn:focus-visible {
  outline: 2px solid var(--accent, #0a84ff);
  outline-offset: 1px;
}
.tachyon-prio__btn:disabled {
  opacity: 0.28;
  cursor: not-allowed;
}
@media (max-width: 640px) {
  .tachyon-prio__list {
    max-height: none;
    overflow-y: visible;
  }
  .tachyon-prio__drag {
    display: none;
  }
  .tachyon-prio__item {
    grid-template-columns: auto minmax(0, 1fr) auto;
    grid-template-rows: auto;
    align-items: start;
    gap: 7px;
    padding: 5px 8px;
    min-height: 42px;
  }
  .tachyon-prio__lead {
    padding-top: 1px;
  }
  .tachyon-prio__rank {
    min-width: 18px;
    height: 18px;
    font-size: 11px;
  }
  .tachyon-prio__main {
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
  }
  .tachyon-prio__title-btn {
    width: 100%;
    font-size: 12.5px;
    line-height: 1.3;
    padding: 0;
    white-space: normal;
    word-break: break-word;
    overflow-wrap: anywhere;
    overflow: visible;
    text-overflow: clip;
  }
  .tachyon-prio__badges {
    flex-wrap: wrap;
    gap: 4px;
  }
  .tachyon-prio__primary-badge,
  .tachyon-prio__type-badge {
    height: 17px;
    padding: 0 5px;
  }
  .tachyon-prio__actions {
    gap: 1px;
    align-self: center;
  }
  .tachyon-prio__btn {
    width: 28px;
    height: 28px;
  }
}
@media (max-width: 375px) {
  .tachyon-prio__item {
    gap: 5px;
    padding: 5px 6px;
  }
  .tachyon-prio__title-btn {
    font-size: 12px;
  }
  .tachyon-prio__btn {
    width: 26px;
    height: 28px;
  }
}
`;

function createEl(
  tag: string,
  attrs: Record<string, any> = {},
  children: Array<Node | string | null | undefined> = [],
): HTMLElement {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || (v === false && k !== 'draggable')) continue;
    if (k === 'class') {
      el.className = String(v);
    } else if (k === 'draggable') {
      el.setAttribute('draggable', v ? 'true' : 'false');
    } else if (k === 'disabled' || k === 'hidden') {
      if (v === true) {
        el.setAttribute(k, '');
        (el as any)[k] = true;
      }
    } else {
      el.setAttribute(k, String(v));
    }
  }
  for (const child of children) {
    if (child != null) {
      el.appendChild(
        typeof child === 'string' ? document.createTextNode(child) : child,
      );
    }
  }
  return el;
}

function renderDragGripIcon(): SVGElement | string {
  if (
    typeof document === 'undefined' ||
    typeof document.createElementNS !== 'function'
  ) {
    return '⋮⋮';
  }
  return svgEl(
    'svg',
    {
      xmlns: 'http://www.w3.org/2000/svg',
      width: '12',
      height: '12',
      viewBox: '0 0 12 12',
      fill: 'currentColor',
      'aria-hidden': 'true',
    },
    [
      svgEl('circle', { cx: '4', cy: '2.5', r: '1' }),
      svgEl('circle', { cx: '8', cy: '2.5', r: '1' }),
      svgEl('circle', { cx: '4', cy: '6', r: '1' }),
      svgEl('circle', { cx: '8', cy: '6', r: '1' }),
      svgEl('circle', { cx: '4', cy: '9.5', r: '1' }),
      svgEl('circle', { cx: '8', cy: '9.5', r: '1' }),
    ],
  );
}

function getKindLabel(kind: PriorityTierKind): string {
  switch (kind) {
    case 'server':
      return tr('Сервер', 'Server');
    case 'source':
      return tr('Источник', 'Source');
    case 'group':
      return tr('Группа', 'Group');
    case 'balancer':
      return tr('Балансировщик', 'Balancer');
    case 'direct':
      return tr('Напрямую', 'Direct');
    default:
      return tr('Уровень', 'Tier');
  }
}

function stripRedundantKindPrefix(
  label: string,
  kind: PriorityTierKind,
): string {
  const prefixesByKind: Record<PriorityTierKind, string[]> = {
    server: ['Server:', 'Сервер:'],
    source: ['Source:', 'Источник:'],
    group: ['Group:', 'Группа:'],
    balancer: ['Balancer:', 'Балансировщик:'],
    direct: [],
    other: [],
  };
  const trimmed = label.trim();
  for (const prefix of prefixesByKind[kind]) {
    if (trimmed.toLowerCase().startsWith(prefix.toLowerCase())) {
      const stripped = trimmed.slice(prefix.length).trim();
      if (stripped) return stripped;
    }
  }
  return trimmed;
}

function lookupUciSectionType(id: string): string {
  const g = globalThis as Record<string, any>;
  if (g.uci && typeof g.uci.get === 'function') {
    try {
      return String(g.uci.get('tachyon', id, '.type') || '').trim();
    } catch {
      return '';
    }
  }
  return '';
}

export function resolvePriorityTierDescriptor(
  value: string,
  choiceMap: Map<string, MultiSelectChoice>,
): PriorityTierDescriptor {
  const choice = choiceMap.get(value);
  const fullLabel = `${choice?.label || value}`.trim();

  let kind: PriorityTierKind = 'other';
  if (value === 'direct') {
    kind = 'direct';
  } else if (value.startsWith('srv:')) {
    kind = 'server';
  } else if (choice?.tierKind) {
    kind = choice.tierKind;
  } else {
    const uciType = lookupUciSectionType(value);
    if (uciType === 'outbound_group') kind = 'group';
    else if (uciType === 'outbound_source') kind = 'source';
    else if (uciType === 'balancer') kind = 'balancer';
    else if (/^(Group|Группа):/i.test(fullLabel)) kind = 'group';
    else if (/^(Source|Источник):/i.test(fullLabel)) kind = 'source';
    else if (/^(Balancer|Балансировщик):/i.test(fullLabel)) kind = 'balancer';
    else if (/^(Server|Сервер):/i.test(fullLabel)) kind = 'server';
  }

  let title = choice?.tierName
    ? `${choice.tierName}`.trim()
    : stripRedundantKindPrefix(fullLabel, kind);
  if (kind === 'source' && choice?.sourceBadge) {
    const badgeText = `[${choice.sourceBadge}]`;
    if (!title.includes(badgeText)) {
      title = `${title} ${badgeText}`;
    }
  }
  if (!title) {
    title = value.startsWith('srv:') ? value.slice(4) : value;
  }

  const rawId = value.startsWith('srv:') ? value.slice(4) : value;
  return {
    value,
    kind,
    kindLabel: getKindLabel(kind),
    title,
    fullLabel: fullLabel || title,
    hasDistinctId: rawId !== title,
  };
}

export function reorderPriorityTierValues(
  values: string[],
  fromIndex: number,
  toIndex: number,
): string[] {
  if (
    fromIndex === toIndex ||
    fromIndex < 0 ||
    toIndex < 0 ||
    fromIndex >= values.length ||
    toIndex >= values.length
  ) {
    return values.slice();
  }
  const next = values.slice();
  const [moved] = next.splice(fromIndex, 1);
  next.splice(toIndex, 0, moved);
  return next;
}

function injectPriorityTiersStyles(): void {
  if (
    typeof document === 'undefined' ||
    !document.head ||
    document.getElementById(PRIORITY_TIERS_STYLE_ID) ||
    typeof document.createElement !== 'function'
  ) {
    return;
  }
  const style = document.createElement('style');
  style.id = PRIORITY_TIERS_STYLE_ID;
  style.textContent = PRIORITY_TIERS_STYLES;
  document.head.appendChild(style);
}

export interface AttachPriorityTiersEditorOptions
  extends AttachSearchableMultiSelectOptions {
  onValuesChange?: (nextValues: string[]) => void;
}

export function attachPriorityTiersEditor(
  widget: any,
  node: HTMLElement | null | undefined,
  config: AttachPriorityTiersEditorOptions = {},
): AttachedDynamicListHandle | null {
  if (!node) return null;

  const existing = (node as any).__tachyonPriorityTiersHandle as
    | AttachedDynamicListHandle
    | undefined;
  if (existing) {
    if (config.choices !== undefined) {
      existing.refreshChoices(config.choices);
    }
    existing.syncFromWidget();
    return existing;
  }

  injectPriorityTiersStyles();
  node.classList.add('tachyon-dynlist-has-priority-tiers');

  let choiceMap = new Map<string, MultiSelectChoice>();
  const setChoiceMap = (
    rawChoices: AttachSearchableMultiSelectOptions['choices'],
  ) => {
    const normalized = normalizeMultiSelectChoices(rawChoices);
    choiceMap = new Map(normalized.map((c) => [c.value, c]));
  };
  if (config.choices !== undefined) {
    setChoiceMap(config.choices);
  }

  let isDisabled = Boolean(
    config.disabled != null ? config.disabled : widget?.options?.disabled,
  );
  const expandedValues = new Set<string>();
  let draggedIndex: number | null = null;
  let dropTargetIndex: number | null = null;
  let dropPosition: 'before' | 'after' = 'before';

  const captionEl = createEl('div', { class: 'tachyon-prio__caption' }, [
    tr(
      'Порядок приоритетов · 1 — основной, далее резерв',
      'Priority order · 1 = primary, then fallback',
    ),
  ]);
  const listEl = createEl('ul', {
    class: 'tachyon-prio__list',
    role: 'list',
    'aria-label': tr(
      'Упорядоченный список уровней приоритета',
      'Ordered list of priority tiers',
    ),
  });
  const containerEl = createEl('div', { class: 'tachyon-prio' }, [
    captionEl,
    listEl,
  ]);

  let msHandle: AttachedDynamicListHandle | null = null;

  const clearDropClasses = () => {
    const rows = Array.from(
      listEl.querySelectorAll('.tachyon-prio__item'),
    ) as HTMLElement[];
    for (const row of rows) {
      row.classList.remove('is-drop-before', 'is-drop-after', 'is-dragging');
    }
  };

  const commitOrder = (
    nextValues: string[],
    focusRestore?: { index: number; selector: string },
  ) => {
    if (!msHandle) return;
    const prevScrollTop = (listEl as any).scrollTop || 0;
    msHandle.setOrderedValues(nextValues);
    if (typeof (listEl as any).scrollTop === 'number') {
      (listEl as any).scrollTop = prevScrollTop;
    }
    if (focusRestore) {
      const targetRow = listEl.querySelector(
        `.tachyon-prio__item[data-index="${focusRestore.index}"]`,
      ) as HTMLElement | null;
      const focusTarget =
        (focusRestore.selector
          ? (targetRow?.querySelector(
              focusRestore.selector,
            ) as HTMLElement | null)
          : targetRow) || targetRow;
      focusTarget?.focus?.();
    }
  };

  const moveItem = (
    values: string[],
    idx: number,
    delta: -1 | 1,
    restoreButtonFocus: boolean,
  ) => {
    const targetIdx = idx + delta;
    if (isDisabled || targetIdx < 0 || targetIdx >= values.length) return;
    let selector = '';
    if (restoreButtonFocus) {
      if (delta < 0) {
        selector =
          targetIdx === 0
            ? '.tachyon-prio__btn--down'
            : '.tachyon-prio__btn--up';
      } else {
        selector =
          targetIdx === values.length - 1
            ? '.tachyon-prio__btn--up'
            : '.tachyon-prio__btn--down';
      }
    }
    commitOrder(reorderPriorityTierValues(values, idx, targetIdx), {
      index: targetIdx,
      selector,
    });
  };

  const renderList = (values: string[]) => {
    const prevScrollTop = (listEl as any).scrollTop || 0;
    while (listEl.firstChild) {
      listEl.removeChild(listEl.firstChild);
    }

    if (values.length === 0) {
      captionEl.hidden = true;
      listEl.appendChild(
        createEl('div', { class: 'tachyon-prio__empty' }, [
          tr(
            'Уровни не выбраны — используются все подключения секции.',
            'No tiers selected — all section connections are used.',
          ),
        ]),
      );
      return;
    }
    captionEl.hidden = false;

    const total = values.length;
    values.forEach((val, idx) => {
      const desc = resolvePriorityTierDescriptor(val, choiceMap);
      const isPrimary = idx === 0;
      const isExpanded = expandedValues.has(val);
      const rowClasses = ['tachyon-prio__item'];
      if (isPrimary) rowClasses.push('is-primary');
      if (isExpanded) rowClasses.push('is-expanded');
      if (isDisabled) rowClasses.push('is-disabled');

      const dragHandle = createEl(
        'span',
        {
          class: 'tachyon-prio__drag',
          'aria-hidden': 'true',
          title: tr(
            'Перетащите для изменения порядка',
            'Drag to change priority',
          ),
        },
        [renderDragGripIcon()],
      );
      const rankEl = createEl(
        'span',
        {
          class: 'tachyon-prio__rank',
          title: `${tr('Приоритет', 'Priority')} ${idx + 1}`,
        },
        [String(idx + 1)],
      );
      const leadEl = createEl('div', { class: 'tachyon-prio__lead' }, [
        dragHandle,
        rankEl,
      ]);

      const badgesChildren: Node[] = [];
      if (isPrimary) {
        badgesChildren.push(
          createEl('span', { class: 'tachyon-prio__primary-badge' }, [
            tr('Основной', 'Primary'),
          ]),
        );
      }
      badgesChildren.push(
        createEl(
          'span',
          { class: `tachyon-prio__type-badge is-${desc.kind}` },
          [desc.kindLabel],
        ),
      );
      const badgesEl = createEl(
        'div',
        { class: 'tachyon-prio__badges' },
        badgesChildren,
      );

      const tooltipText = desc.hasDistinctId
        ? `${desc.fullLabel}\nID: ${val}`
        : desc.fullLabel;
      const titleBtn = createEl(
        'button',
        {
          type: 'button',
          class: 'tachyon-prio__title-btn',
          title: tooltipText,
          'aria-expanded': isExpanded ? 'true' : 'false',
        },
        [desc.title],
      ) as HTMLButtonElement;
      const mainRowEl = createEl('div', { class: 'tachyon-prio__main' }, [
        titleBtn,
        badgesEl,
      ]);
      const subMetaEl = createEl('span', { class: 'tachyon-prio__submeta' }, [
        desc.hasDistinctId ? `${desc.fullLabel} · ID: ${val}` : desc.fullLabel,
      ]);
      const contentEl = createEl('div', { class: 'tachyon-prio__content' }, [
        mainRowEl,
        subMetaEl,
      ]);

      const upBtn = createEl(
        'button',
        {
          type: 'button',
          class: 'tachyon-prio__btn tachyon-prio__btn--up',
          disabled: isDisabled || idx === 0,
          'aria-label': `${tr('Повысить приоритет', 'Move up')}: ${desc.title}`,
          title: tr('Переместить выше (Alt+↑)', 'Move up (Alt+↑)'),
        },
        [renderChevronUpIcon(14)],
      ) as HTMLButtonElement;
      const downBtn = createEl(
        'button',
        {
          type: 'button',
          class: 'tachyon-prio__btn tachyon-prio__btn--down',
          disabled: isDisabled || idx === total - 1,
          'aria-label': `${tr('Понизить приоритет', 'Move down')}: ${desc.title}`,
          title: tr('Переместить ниже (Alt+↓)', 'Move down (Alt+↓)'),
        },
        [renderChevronDownIcon(14)],
      ) as HTMLButtonElement;
      const removeBtn = createEl(
        'button',
        {
          type: 'button',
          class: 'tachyon-prio__btn tachyon-prio__btn--remove',
          disabled: isDisabled,
          'aria-label': `${tr('Удалить', 'Remove')}: ${desc.title}`,
          title: tr('Удалить из списка', 'Remove from list'),
        },
        [renderXIcon(14)],
      ) as HTMLButtonElement;

      const actionsEl = createEl('div', { class: 'tachyon-prio__actions' }, [
        upBtn,
        downBtn,
        removeBtn,
      ]);

      const row = createEl(
        'li',
        {
          class: rowClasses.join(' '),
          role: 'listitem',
          tabindex: '0',
          draggable: !isDisabled && total > 1,
          'data-value': val,
          'data-index': String(idx),
        },
        [leadEl, contentEl, actionsEl],
      );

      titleBtn.addEventListener('click', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        const nextExpanded = !expandedValues.has(val);
        if (nextExpanded) expandedValues.add(val);
        else expandedValues.delete(val);
        row.classList.toggle('is-expanded', nextExpanded);
        titleBtn.setAttribute('aria-expanded', nextExpanded ? 'true' : 'false');
      });

      upBtn.addEventListener('click', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        moveItem(values, idx, -1, true);
      });

      downBtn.addEventListener('click', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        moveItem(values, idx, 1, true);
      });

      removeBtn.addEventListener('click', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        if (isDisabled) return;
        const next = values.filter((_, i) => i !== idx);
        const nextFocusIdx = Math.min(idx, next.length - 1);
        commitOrder(
          next,
          nextFocusIdx >= 0
            ? { index: nextFocusIdx, selector: '.tachyon-prio__btn--remove' }
            : undefined,
        );
        if (next.length === 0) {
          msHandle?.trigger?.focus?.();
        }
      });

      row.addEventListener('keydown', (ev: KeyboardEvent) => {
        if (isDisabled) return;
        if (ev.altKey && ev.key === 'ArrowUp') {
          ev.preventDefault();
          moveItem(values, idx, -1, false);
        } else if (ev.altKey && ev.key === 'ArrowDown') {
          ev.preventDefault();
          moveItem(values, idx, 1, false);
        } else if (
          ev.target === row &&
          (ev.key === 'Delete' || ev.key === 'Backspace')
        ) {
          ev.preventDefault();
          commitOrder(values.filter((_, i) => i !== idx));
        }
      });

      row.addEventListener('dragstart', (ev: DragEvent) => {
        if (isDisabled || total <= 1) {
          ev.preventDefault();
          return;
        }
        draggedIndex = idx;
        row.classList.add('is-dragging');
        if (ev.dataTransfer) {
          ev.dataTransfer.effectAllowed = 'move';
          try {
            ev.dataTransfer.setData('text/plain', val);
          } catch {
            /* ignore in synthetic DragEvent */
          }
        }
      });

      row.addEventListener('dragover', (ev: DragEvent) => {
        if (isDisabled || draggedIndex === null || draggedIndex === idx) return;
        ev.preventDefault();
        if (ev.dataTransfer) {
          ev.dataTransfer.dropEffect = 'move';
        }
        const rect = row.getBoundingClientRect?.();
        const isAfter =
          rect && rect.height > 0
            ? ev.clientY - rect.top > rect.height / 2
            : idx > draggedIndex;
        dropTargetIndex = idx;
        dropPosition = isAfter ? 'after' : 'before';
        clearDropClasses();
        listEl
          .querySelector(`.tachyon-prio__item[data-index="${draggedIndex}"]`)
          ?.classList.add('is-dragging');
        row.classList.add(isAfter ? 'is-drop-after' : 'is-drop-before');
      });

      row.addEventListener('dragleave', () => {
        row.classList.remove('is-drop-before', 'is-drop-after');
      });

      row.addEventListener('drop', (ev: DragEvent) => {
        if (isDisabled || draggedIndex === null) return;
        ev.preventDefault();
        const srcIdx = draggedIndex;
        let dstIdx = dropTargetIndex !== null ? dropTargetIndex : idx;
        if (dropPosition === 'after') dstIdx += 1;
        if (srcIdx < dstIdx) dstIdx -= 1;
        dstIdx = Math.max(0, Math.min(total - 1, dstIdx));
        draggedIndex = null;
        dropTargetIndex = null;
        clearDropClasses();
        if (srcIdx !== dstIdx) {
          commitOrder(reorderPriorityTierValues(values, srcIdx, dstIdx));
        }
      });

      row.addEventListener('dragend', () => {
        draggedIndex = null;
        dropTargetIndex = null;
        clearDropClasses();
      });

      listEl.appendChild(row);
    });

    if (typeof (listEl as any).scrollTop === 'number') {
      (listEl as any).scrollTop = prevScrollTop;
    }
  };

  msHandle = attachSearchableCheckboxMultiSelect(widget, node, {
    ...config,
    showChips: false,
    onValuesChange: (nextValues) => {
      renderList(nextValues);
      config.onValuesChange?.(nextValues);
    },
  });

  if (!msHandle) {
    node.classList.remove('tachyon-dynlist-has-priority-tiers');
    return null;
  }

  if (config.choices === undefined && widget?.choices) {
    setChoiceMap(widget.choices);
  }

  const addItemEl =
    node.querySelector(':scope > .add-item') || node.querySelector('.add-item');
  if (addItemEl && typeof node.insertBefore === 'function') {
    node.insertBefore(containerEl, addItemEl);
  } else {
    node.appendChild(containerEl);
  }

  renderList(msHandle.getValues());

  const origRefresh = msHandle.refreshChoices;
  const origSetDisabled = msHandle.setDisabled;
  const origDestroy = msHandle.destroy;

  const refreshChoices = (
    nextChoices: AttachSearchableMultiSelectOptions['choices'],
  ) => {
    setChoiceMap(nextChoices);
    origRefresh(nextChoices);
    renderList(msHandle!.getValues());
  };

  const wrappedHandle: AttachedDynamicListHandle = {
    ...msHandle,
    refreshChoices,
    updateChoices: refreshChoices,
    setValues: (nextValues, opts) => {
      msHandle!.setValues(nextValues, opts);
      renderList(msHandle!.getValues());
    },
    setDisabled: (disabled) => {
      isDisabled = Boolean(disabled);
      origSetDisabled(isDisabled);
      renderList(msHandle!.getValues());
    },
    destroy: () => {
      node.classList.remove('tachyon-dynlist-has-priority-tiers');
      delete (node as any).__tachyonPriorityTiersHandle;
      if (containerEl.parentNode) {
        containerEl.parentNode.removeChild(containerEl);
      }
      origDestroy();
    },
  };

  (node as any).__tachyonPriorityTiersHandle = wrappedHandle;
  return wrappedHandle;
}

export interface PriorityTierInheritanceResolution {
  mode: 'override' | 'inherited' | 'empty';
  sectionOverrideLevels: string[];
  balancerLevels: string[];
  effectiveLevels: string[];
}

function normalizePriorityLevelsInput(
  raw?: string[] | string | null,
): string[] {
  if (!raw) return [];
  if (Array.isArray(raw)) {
    return raw.map((item) => String(item || '').trim()).filter(Boolean);
  }
  const str = String(raw || '').trim();
  if (!str) return [];
  if (str.startsWith('srv:')) return [str];
  return str
    .split(/[\s,]+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

export function resolvePriorityTierInheritance(input: {
  perBalancerLevels?: string[] | string | null;
  sectionLegacyLevels?: string[] | string | null;
  balancerLevels?: string[] | string | null;
}): PriorityTierInheritanceResolution {
  const perBal = normalizePriorityLevelsInput(input.perBalancerLevels);
  const legacySec = normalizePriorityLevelsInput(input.sectionLegacyLevels);
  const sectionOverrideLevels = perBal.length > 0 ? perBal : legacySec;
  const balancerLevels = normalizePriorityLevelsInput(input.balancerLevels);

  if (sectionOverrideLevels.length > 0) {
    return {
      mode: 'override',
      sectionOverrideLevels,
      balancerLevels,
      effectiveLevels: sectionOverrideLevels.slice(),
    };
  }
  if (balancerLevels.length > 0) {
    return {
      mode: 'inherited',
      sectionOverrideLevels: [],
      balancerLevels,
      effectiveLevels: balancerLevels.slice(),
    };
  }
  return {
    mode: 'empty',
    sectionOverrideLevels: [],
    balancerLevels: [],
    effectiveLevels: [],
  };
}
