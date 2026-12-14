/* eslint-disable @typescript-eslint/no-explicit-any */
import { attachSearchableCheckboxMultiSelect } from './searchableCheckboxMultiSelect';

const KEENETIC_POLICIES_ENDPOINT = '/api/keenetic/policies';

export const KEENETIC_TOKEN_HINT =
  'Создайте токен в веб-интерфейсе Keenetic: Пользователи → Токены доступа → Добавить токен, и сохраните его в /opt/etc/tachyon-rci.token';

export interface NormalizedKeeneticPolicyChoices {
  choices: Record<string, string>;
  tokenOk: boolean;
  cached: boolean;
  error: string;
}

let keeneticPolicyChoicesCache: Record<string, string> | null = null;
let keeneticPolicyChoicesPromise: Promise<NormalizedKeeneticPolicyChoices> | null =
  null;

function normalizeOptionValues(value: unknown): string[] {
  if (!value) {
    return [];
  }

  if (Array.isArray(value)) {
    return value
      .filter(Boolean)
      .map((item) => `${item}`.trim())
      .filter(Boolean);
  }

  return `${value}`
    .split(/\s+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

export function policyChoiceLabel(id: string, description?: string): string {
  const desc = `${description ?? ''}`.trim();
  return desc ? `${desc} (${id})` : id;
}

export function normalizeKeeneticPolicyPayload(
  payload: unknown,
  savedValues?: string[],
): NormalizedKeeneticPolicyChoices {
  const result: NormalizedKeeneticPolicyChoices = {
    choices: {},
    tokenOk: false,
    cached: false,
    error: 'malformed',
  };

  if (!payload || typeof payload !== 'object' || Array.isArray(payload)) {
    return result;
  }

  const record = payload as Record<string, unknown>;
  const cached = Boolean(record.cached);
  const error =
    typeof record.error === 'string' && record.error ? record.error : '';

  if (record.token_ok !== true) {
    result.cached = cached;
    result.error = error || 'malformed';
    return result;
  }

  const policies = Array.isArray(record.policies) ? record.policies : [];
  const choices: Record<string, string> = {};
  for (const rawPolicy of policies) {
    if (!rawPolicy || typeof rawPolicy !== 'object') {
      continue;
    }
    const policy = rawPolicy as Record<string, unknown>;
    const id = `${policy.id ?? ''}`.trim();
    if (!id) {
      continue;
    }
    const description = `${policy.description ?? ''}`.trim();
    choices[id] = policyChoiceLabel(id, description);
  }

  for (const rawValue of savedValues ?? []) {
    const id = `${rawValue ?? ''}`.trim();
    if (!id || id in choices) {
      continue;
    }
    choices[id] = id;
  }

  result.choices = choices;
  result.tokenOk = true;
  result.cached = cached;
  result.error = '';
  return result;
}

function loadKeeneticPolicyChoices(): Promise<NormalizedKeeneticPolicyChoices> {
  if (keeneticPolicyChoicesCache) {
    return Promise.resolve({
      choices: keeneticPolicyChoicesCache,
      tokenOk: true,
      cached: false,
      error: '',
    });
  }

  if (keeneticPolicyChoicesPromise) {
    return keeneticPolicyChoicesPromise;
  }

  keeneticPolicyChoicesPromise = fetch(KEENETIC_POLICIES_ENDPOINT)
    .then((response) => response.json())
    .then((payload: unknown) => normalizeKeeneticPolicyPayload(payload))
    .catch(() => ({
      choices: {} as Record<string, string>,
      tokenOk: false,
      cached: false,
      error: 'fetch_failed',
    }))
    .then((normalized) => {
      if (normalized.tokenOk && !keeneticPolicyChoicesCache) {
        keeneticPolicyChoicesCache = normalized.choices;
      }
      return normalized;
    })
    .finally(() => {
      keeneticPolicyChoicesPromise = null;
    });

  return keeneticPolicyChoicesPromise;
}

export function invalidateKeeneticPolicyChoices(): void {
  keeneticPolicyChoicesPromise = null;
  keeneticPolicyChoicesCache = null;
}

export function createKeeneticPolicyDynamicListWidget(
  option: any,
  sectionId: string,
  cfgvalue: unknown,
): Promise<HTMLElement> {
  return loadKeeneticPolicyChoices().then((normalized) => {
    if (normalized.error === 'not_keenetic') {
      const hiddenNode = document.createElement('div');
      hiddenNode.className = 'hide';
      return hiddenNode;
    }

    const values = normalizeOptionValues(
      cfgvalue != null ? cfgvalue : option?.default,
    );
    const baseChoices: Record<string, string> = normalized.tokenOk
      ? { ...normalized.choices }
      : {};
    for (const val of values) {
      if (!(val in baseChoices)) {
        baseChoices[val] = val;
      }
    }

    const DynamicListCtor = ui.DynamicList!;
    const widget = new DynamicListCtor(values, baseChoices, {
      id: option.cbid(sectionId),
      sort: Object.keys(baseChoices),
      optional: option.optional || option.rmempty,
      datatype: option.datatype,
      placeholder: option.placeholder,
      validate: option.validate?.bind(option, sectionId),
      disabled:
        option.readonly != null ? option.readonly : option.map?.readonly,
    });
    const node = widget.render();

    let choicesLoaded = Boolean(normalized.tokenOk);
    let choicesLoading = false;
    let msHandle: any = null;

    const loadChoices = () => {
      if (choicesLoaded || choicesLoading) {
        return;
      }

      choicesLoading = true;
      loadKeeneticPolicyChoices()
        .then(({ choices, tokenOk, error }) => {
          if (!tokenOk) {
            if (
              error === 'rci_token_missing' ||
              error === 'rci_token_unreadable' ||
              error === 'unauthorized'
            ) {
              ui.addNotification(
                null,
                E('div', {}, KEENETIC_TOKEN_HINT),
                'error',
              );
            }
            return;
          }

          const merged: Record<string, string> = { ...choices };
          for (const val of values) {
            if (!(val in merged)) {
              merged[val] = val;
            }
          }

          widget.clearChoices();
          const sortedKeys = Object.keys(merged);
          widget.addChoices(sortedKeys, merged);
          choicesLoaded = true;
          msHandle?.refreshChoices(
            sortedKeys.map((key) => ({
              value: key,
              label: merged[key] || key,
            })),
          );
        })
        .finally(() => {
          choicesLoading = false;
        });
    };

    msHandle = attachSearchableCheckboxMultiSelect(widget, node, {
      choices: baseChoices,
      allowCustom: false,
      placeholder: option.placeholder,
      option,
      sectionId,
      onBeforeOpen: loadChoices,
    });

    const maybeLoadChoices = (ev: Event) => {
      const target = ev.target as HTMLElement | null;
      if (
        target &&
        typeof target.closest === 'function' &&
        (target.closest('.cbi-dropdown') || target.closest('.tachyon-ms'))
      ) {
        loadChoices();
      }
    };

    node.addEventListener('mousedown', maybeLoadChoices, true);
    node.addEventListener('focusin', maybeLoadChoices, true);

    return node;
  });
}
