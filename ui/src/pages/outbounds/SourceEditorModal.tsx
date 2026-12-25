import { useState } from 'preact/hooks';
import type { AmneziaPremiumMeta, OutboundSource } from '../../api/types';
import { Button } from '../../components/Button';
import { Input, Select, Toggle } from '../../components/Controls';
import { Modal } from '../../components/Modal';
import { t } from '../../i18n';
import { isValidHttpUrl, parseMultilineList } from '../../validators/network';
import {
  validateAmneziaCountries,
  validateOutboundJson,
  validateProxyList,
} from '../../validators/proxyUri';
import { AmneziaPremiumFields } from './AmneziaPremiumFields';
import styles from './OutboundsPage.module.css';

const SOURCE_TYPES = [
  { value: 'subscription', label: 'Subscription URL' },
  { value: 'proxy_links', label: 'Proxy Share Links' },
  { value: 'amnezia_premium', label: 'Amnezia Premium (vpn://)' },
  { value: 'amnezia_config', label: 'Amnezia / AWG Config' },
  { value: 'awg', label: 'AmneziaWG / WireGuard' },
  { value: 'warp', label: 'Cloudflare WARP' },
  { value: 'masque', label: 'MASQUE (HTTP/3)' },
  { value: 'custom_json', label: 'Custom Outbound JSON' },
];

function makeSourceId(): string {
  return `src_${Date.now().toString(36)}`;
}

export function SourceEditorModal({
  open,
  initial,
  onClose,
  onSave,
}: {
  open: boolean;
  initial: OutboundSource | null;
  onClose: () => void;
  onSave: (payload: Partial<OutboundSource>) => Promise<void>;
}) {
  const [name, setName] = useState(initial?.name || '');
  const [enabled, setEnabled] = useState(initial ? initial.enabled : true);
  const [sourceType, setSourceType] = useState(
    initial?.source_type || 'subscription',
  );
  const [subUrls, setSubUrls] = useState(
    (initial?.subscription_urls || []).join('\n'),
  );
  const [proxyLinks, setProxyLinks] = useState(
    (initial?.proxy_links || []).join('\n'),
  );
  const [amneziaText, setAmneziaText] = useState(
    initial?.amnezia_conf_text || '',
  );
  const [customJson, setCustomJson] = useState(initial?.custom_json || '');
  const [amzKey, setAmzKey] = useState(initial?.amnezia_premium_key || '');
  const [amzProto, setAmzProto] = useState(
    initial?.amnezia_premium_protocol || 'auto',
  );
  const [amzCountries, setAmzCountries] = useState(
    (initial?.amnezia_premium_countries || []).join(', '),
  );
  const [amzEndpoint, setAmzEndpoint] = useState(
    initial?.amnezia_premium_endpoint || '',
  );
  const [amzPubKey, setAmzPubKey] = useState(
    initial?.amnezia_premium_public_key || '',
  );
  const [amzMeta, setAmzMeta] = useState<AmneziaPremiumMeta | null>(
    initial?.amnezia_premium_meta || null,
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const handleSubmit = async () => {
    const cleanName = name.trim();
    if (!cleanName) {
      setError(t('outbounds.errNameRequired'));
      return;
    }

    const payload: Partial<OutboundSource> = {
      id: initial?.id || makeSourceId(),
      name: cleanName,
      enabled,
      source_type: sourceType,
    };

    if (sourceType === 'subscription') {
      const urls = parseMultilineList(subUrls);
      if (urls.length === 0) {
        setError(t('outbounds.errUrlRequired'));
        return;
      }
      const bad = urls.find((u) => !isValidHttpUrl(u));
      if (bad) {
        setError(`${t('outbounds.errBadUrl')}: ${bad}`);
        return;
      }
      payload.subscription_urls = urls;
    } else if (sourceType === 'proxy_links') {
      const parsed = validateProxyList(proxyLinks);
      if (parsed.errors.length > 0) {
        const first = parsed.errors[0];
        setError(`Line ${first.line}: ${first.error}`);
        return;
      }
      if (parsed.valid.length === 0) {
        setError(t('outbounds.errLinksRequired'));
        return;
      }
      payload.proxy_links = parsed.valid;
    } else if (sourceType === 'amnezia_premium') {
      if (!amzKey.trim()) {
        setError(t('amnezia.errEmptyKey'));
        return;
      }
      const countriesCheck = validateAmneziaCountries(amzCountries);
      if (!countriesCheck.ok) {
        setError(countriesCheck.error);
        return;
      }
      if (amzEndpoint.trim() && !isValidHttpUrl(amzEndpoint.trim())) {
        setError(`${t('outbounds.errBadUrl')}: ${amzEndpoint.trim()}`);
        return;
      }
      payload.amnezia_premium_key = amzKey.trim();
      payload.amnezia_premium_protocol = amzProto || 'auto';
      payload.amnezia_premium_countries = countriesCheck.countries;
      payload.amnezia_premium_endpoint = amzEndpoint.trim();
      payload.amnezia_premium_public_key = amzPubKey.trim();
      if (amzMeta) {
        payload.amnezia_premium_meta = amzMeta;
      }
    } else if (sourceType === 'amnezia_config' || sourceType === 'awg') {
      payload.amnezia_conf_text = amneziaText;
    } else if (sourceType === 'custom_json') {
      const check = validateOutboundJson(customJson);
      if (!check.ok) {
        setError(check.error);
        return;
      }
      payload.custom_json = customJson.trim();
    }

    setError('');
    setSaving(true);
    try {
      await onSave(payload);
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : t('outbounds.errSave'));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      title={initial ? t('outbounds.editTitle') : t('outbounds.newTitle')}
      onClose={onClose}
      maxWidth={680}
      footer={
        <>
          <Button onClick={onClose} disabled={saving}>
            {t('app.cancel')}
          </Button>
          <Button
            variant="primary"
            onClick={() => void handleSubmit()}
            disabled={saving}
          >
            {saving ? t('app.loading') : t('app.save')}
          </Button>
        </>
      }
    >
      <div class={styles.formGrid}>
        {error && <div class={styles.errorBox}>{error}</div>}

        <label class={styles.field}>
          <span>{t('outbounds.name')}</span>
          <Input
            value={name}
            onInput={(ev) => setName((ev.target as HTMLInputElement).value)}
          />
        </label>

        <label class={styles.field}>
          <span>{t('outbounds.type')}</span>
          <Select
            value={sourceType}
            onChange={(ev) =>
              setSourceType((ev.target as HTMLSelectElement).value)
            }
          >
            {SOURCE_TYPES.map((st) => (
              <option key={st.value} value={st.value}>
                {st.label}
              </option>
            ))}
          </Select>
        </label>

        <Toggle
          checked={enabled}
          onChange={setEnabled}
          label={t('sections.enabled')}
        />

        {sourceType === 'subscription' && (
          <label class={styles.field}>
            <span>{t('outbounds.subUrls')}</span>
            <textarea
              class={styles.textarea}
              rows={3}
              placeholder="https://example.com/sub"
              value={subUrls}
              onInput={(ev) =>
                setSubUrls((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
        )}

        {sourceType === 'proxy_links' && (
          <label class={styles.field}>
            <span>{t('outbounds.proxyLinks')}</span>
            <textarea
              class={styles.textarea}
              rows={5}
              placeholder="vless://..."
              value={proxyLinks}
              onInput={(ev) =>
                setProxyLinks((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
        )}

        {sourceType === 'amnezia_premium' && (
          <AmneziaPremiumFields
            sourceId={initial?.id}
            apiKey={amzKey}
            onApiKeyChange={setAmzKey}
            protocol={amzProto}
            onProtocolChange={setAmzProto}
            countriesText={amzCountries}
            onCountriesTextChange={setAmzCountries}
            endpoint={amzEndpoint}
            onEndpointChange={setAmzEndpoint}
            publicKey={amzPubKey}
            onPublicKeyChange={setAmzPubKey}
            meta={amzMeta}
            onMetaChange={setAmzMeta}
          />
        )}

        {(sourceType === 'amnezia_config' || sourceType === 'awg') && (
          <label class={styles.field}>
            <span>{t('outbounds.amneziaConf')}</span>
            <textarea
              class={styles.textarea}
              rows={6}
              placeholder="[Interface]&#10;PrivateKey = ..."
              value={amneziaText}
              onInput={(ev) =>
                setAmneziaText((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
        )}

        {sourceType === 'custom_json' && (
          <label class={styles.field}>
            <span>{t('outbounds.customJson')}</span>
            <textarea
              class={styles.textarea}
              rows={6}
              placeholder='{"type":"socks","server":"127.0.0.1","server_port":1080}'
              value={customJson}
              onInput={(ev) =>
                setCustomJson((ev.target as HTMLTextAreaElement).value)
              }
            />
          </label>
        )}
      </div>
    </Modal>
  );
}
