import { useState } from 'preact/hooks';
import { inspectAmneziaPremium } from '../../api/client';
import type {
  AmneziaPremiumLocation,
  AmneziaPremiumMeta,
} from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Input, Select } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import {
  MAX_AMNEZIA_COUNTRIES,
  validateAmneziaCountries,
} from '../../validators/proxyUri';
import styles from './OutboundsPage.module.css';

export function AmneziaPremiumFields({
  sourceId,
  apiKey,
  onApiKeyChange,
  protocol,
  onProtocolChange,
  countriesText,
  onCountriesTextChange,
  endpoint,
  onEndpointChange,
  publicKey,
  onPublicKeyChange,
  meta,
  onMetaChange,
}: {
  sourceId?: string;
  apiKey: string;
  onApiKeyChange: (val: string) => void;
  protocol: string;
  onProtocolChange: (val: string) => void;
  countriesText: string;
  onCountriesTextChange: (val: string) => void;
  endpoint: string;
  onEndpointChange: (val: string) => void;
  publicKey: string;
  onPublicKeyChange: (val: string) => void;
  meta: AmneziaPremiumMeta | null;
  onMetaChange: (next: AmneziaPremiumMeta) => void;
}) {
  const [inspecting, setInspecting] = useState(false);
  const [inspectError, setInspectError] = useState('');
  const [showOverrides, setShowOverrides] = useState(
    Boolean(endpoint.trim() || publicKey.trim()),
  );

  const locations: AmneziaPremiumLocation[] = meta?.locations || [];
  const parsedCountries = validateAmneziaCountries(countriesText).countries;

  const handleInspect = async () => {
    const cleanKey = apiKey.trim();
    if (!cleanKey) {
      setInspectError(t('amnezia.errEmptyKey'));
      return;
    }
    setInspecting(true);
    setInspectError('');
    try {
      const res = await inspectAmneziaPremium({
        key: cleanKey,
        source_id: sourceId,
        endpoint: endpoint.trim() || undefined,
        public_key: publicKey.trim() || undefined,
        fetch_account: true,
      });
      if (!res.ok) {
        throw new Error(res.error || t('amnezia.errInspect'));
      }
      if (res.meta) {
        onMetaChange(res.meta);
      } else if (res.info?.available_countries) {
        onMetaChange({
          ...(meta || {}),
          locations: res.info.available_countries,
        });
      }
      pushToast(t('amnezia.inspectOk'), 'ok');
    } catch (err) {
      setInspectError(
        err instanceof Error ? err.message : t('amnezia.errInspect'),
      );
    } finally {
      setInspecting(false);
    }
  };

  const toggleCountry = (code: string) => {
    const cc = code.trim().toUpperCase();
    if (!cc) return;
    const next = [...parsedCountries];
    const idx = next.indexOf(cc);
    if (idx >= 0) {
      next.splice(idx, 1);
    } else if (next.length < MAX_AMNEZIA_COUNTRIES) {
      next.push(cc);
    } else {
      pushToast(
        t('amnezia.countryLimit', { max: MAX_AMNEZIA_COUNTRIES }),
        'warn',
      );
      return;
    }
    onCountriesTextChange(next.join(', '));
  };

  return (
    <div class={styles.formGrid}>
      <label class={styles.field}>
        <span>{t('amnezia.keyLabel')}</span>
        <textarea
          class={styles.textarea}
          rows={3}
          placeholder="vpn://..."
          value={apiKey}
          onInput={(ev) =>
            onApiKeyChange((ev.target as HTMLTextAreaElement).value)
          }
        />
      </label>

      <div class={styles.inlineRow}>
        <Button
          size="sm"
          onClick={() => void handleInspect()}
          disabled={inspecting}
        >
          {inspecting ? t('app.loading') : t('amnezia.inspect')}
        </Button>
        {meta?.subscription_status && (
          <Badge tone={meta.subscription_status === 'active' ? 'ok' : 'warn'}>
            {meta.subscription_status}
          </Badge>
        )}
        {meta?.active_countries && meta.active_countries.length > 0 && (
          <Badge tone="accent">
            {t('amnezia.active')}: {meta.active_countries.join(', ')}
          </Badge>
        )}
      </div>

      {inspectError && <div class={styles.errorBox}>{inspectError}</div>}
      {meta?.last_error && (
        <div class={styles.errorBox}>{meta.last_error}</div>
      )}

      <label class={styles.field}>
        <span>{t('amnezia.protocol')}</span>
        <Select
          value={protocol || 'auto'}
          onChange={(ev) =>
            onProtocolChange((ev.target as HTMLSelectElement).value)
          }
        >
          <option value="auto">{t('amnezia.protoAuto')}</option>
          <option value="awg">AmneziaWG (AWG)</option>
          <option value="vless">VLESS / Xray</option>
          <option value="all">{t('amnezia.protoAll')}</option>
        </Select>
      </label>

      <label class={styles.field}>
        <span>{t('amnezia.countriesLabel', { max: MAX_AMNEZIA_COUNTRIES })}</span>
        <Input
          value={countriesText}
          placeholder="DE"
          onInput={(ev) =>
            onCountriesTextChange((ev.target as HTMLInputElement).value)
          }
        />
        <span class={styles.hint}>{t('amnezia.countriesHint')}</span>
      </label>

      {locations.length > 0 && (
        <div class={styles.chipGrid}>
          {locations.slice(0, 32).map((loc) => {
            const cc = String(loc.country_code || '')
              .trim()
              .toUpperCase();
            if (!cc) return null;
            const selected = parsedCountries.includes(cc);
            return (
              <button
                key={cc}
                type="button"
                class={`${styles.chip} ${selected ? styles.chipActive : ''}`}
                onClick={() => toggleCountry(cc)}
              >
                {loc.country_name ? `${cc} (${loc.country_name})` : cc}
              </button>
            );
          })}
        </div>
      )}

      <button
        type="button"
        class={styles.detailsToggle}
        onClick={() => setShowOverrides((v) => !v)}
      >
        {showOverrides ? '▾' : '▸'} {t('amnezia.overrides')}
      </button>

      {showOverrides && (
        <div class={styles.formGrid}>
          <label class={styles.field}>
            <span>{t('amnezia.endpoint')}</span>
            <Input
              value={endpoint}
              placeholder="https://gw.example.com"
              onInput={(ev) =>
                onEndpointChange((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <label class={styles.field}>
            <span>{t('amnezia.publicKey')}</span>
            <textarea
              class={styles.textarea}
              rows={3}
              placeholder="-----BEGIN PUBLIC KEY-----"
              value={publicKey}
              onInput={(ev) =>
                onPublicKeyChange((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
        </div>
      )}
    </div>
  );
}
