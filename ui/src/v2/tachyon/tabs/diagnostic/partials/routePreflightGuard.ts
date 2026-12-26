// @ts-nocheck
/* eslint-disable */
import { hasEditionFeature } from '../../../helpers/edition';
import { runtimeClient } from '../../../services/runtimeClient';
import type { Tachyon } from '../../../types';

/**
 * Render and hydrate the non-blocking preflight route conflict / regression banner
 * inside Route Decision Explainer (Full edition only).
 */
export function mountRoutePreflightGuard(): HTMLElement | null {
  if (!hasEditionFeature('monitoring_full')) {
    return null;
  }

  const preflightContainer = E('div', {
    class: 'tachyon-route-preflight-guard',
    style: 'display: none; margin-bottom: 10px;',
  });

  const loadPreflightGuard = async () => {
    try {
      const planFn = (
        runtimeClient as {
          getConfigPlan?: () => Promise<Tachyon.ConfigPlanReport | null>;
        }
      ).getConfigPlan;
      if (typeof planFn !== 'function') return;
      const plan = await planFn.call(runtimeClient);
      if (!plan) return;
      const routeWarnings = Array.isArray(plan.route_warnings)
        ? plan.route_warnings
        : [];
      const routeDiffs = Array.isArray(plan.route_regressions)
        ? plan.route_regressions
        : [];
      const plainWarnings = Array.isArray(plan.warnings) ? plan.warnings : [];
      if (
        plainWarnings.length === 0 &&
        routeWarnings.length === 0 &&
        routeDiffs.length === 0
      ) {
        return;
      }
      const items: HTMLElement[] = [];
      for (const w of plainWarnings.slice(0, 6)) {
        items.push(E('li', { style: 'margin: 2px 0;' }, `${w}`));
      }
      for (const rw of routeWarnings.slice(0, 6)) {
        items.push(
          E(
            'li',
            { style: 'margin: 2px 0;' },
            `[${rw.code}] ${rw.section_id} ← ${rw.shadowed_by}${rw.sample ? ` (${rw.sample})` : ''}`,
          ),
        );
      }
      for (const diff of routeDiffs.slice(0, 6)) {
        items.push(
          E('li', { style: 'margin: 2px 0;' }, [
            E('strong', {}, `${diff.target}: `),
            diff.undetermined
              ? E(
                  'span',
                  {
                    class: 'badge',
                    style:
                      'background: #6c757d; color: #fff; padding: 1px 6px; border-radius: 4px; font-size: 11px; margin-right: 4px; font-weight: 600;',
                  },
                  _('Undetermined'),
                )
              : '',
            E('span', {}, diff.reason),
          ]),
        );
      }
      const card = E(
        'div',
        {
          class: 'alert-message warning',
          style: 'padding: 10px 12px; font-size: 12px;',
        },
        [
          E(
            'strong',
            { style: 'display: block; margin-bottom: 4px;' },
            _('Preflight route conflicts'),
          ),
          E('ul', { style: 'margin: 0; padding-left: 18px;' }, items),
        ],
      );
      preflightContainer.innerHTML = '';
      preflightContainer.appendChild(card);
      preflightContainer.style.display = 'block';
    } catch {
      // Optional diagnostic banner must never disrupt route explain flow
    }
  };

  void loadPreflightGuard();
  return preflightContainer;
}
