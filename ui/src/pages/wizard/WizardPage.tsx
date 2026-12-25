import { useState } from 'preact/hooks';
import {
  inspectAmneziaPremium,
  previewWizard,
  saveSection,
  saveSource,
} from '../../api/client';
import type { AmneziaPremiumLocation, OutboundSource } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { isValidHttpUrl } from '../../validators/network';
import {
  MAX_AMNEZIA_COUNTRIES,
  validateAmneziaCountries,
  validateProxyList,
} from '../../validators/proxyUri';
import styles from './WizardPage.module.css';

const DEFAULT_PRESET_LISTS = ['youtube', 'discord', 'russia_outside'];
const EXTRA_PRESET_LISTS = ['telegram', 'twitter', 'instagram', 'openai'];

function detectType(raw: string): string {
  const s = raw.trim();
  if (/^vpn:\/\//i.test(s)) return 'amnezia_premium';
  if (/\[Interface\]/i.test(s) && /\[Peer\]/i.test(s)) return 'amnezia_config';
  if (isValidHttpUrl(s)) return 'subscription';
  if (validateProxyList(s).valid.length > 0) return 'proxy_links';
  return 'unknown';
}

export function WizardPage() {
  const [step, setStep] = useState<1 | 2 | 3>(1);
  const [rawInput, setRawInput] = useState('');
  const [detectedType, setDetectedType] = useState('');
  const [sourceName, setSourceName] = useState('');
  const [countriesText, setCountriesText] = useState('');
  const [locations, setLocations] = useState<AmneziaPremiumLocation[]>([]);
  const [selectedLists, setSelectedLists] = useState<string[]>([
    ...DEFAULT_PRESET_LISTS,
  ]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [previewSummary, setPreviewSummary] = useState('');

  const handleInspect = async () => {
    const clean = rawInput.trim();
    if (!clean) {
      setError(t('wizard.errEmpty'));
      return;
    }
    const kind = detectType(clean);
    if (kind === 'unknown') {
      setError(t('wizard.errUnknown'));
      return;
    }
    setDetectedType(kind);
    setSourceName((prev) =>
      prev.trim()
        ? prev
        : kind === 'amnezia_premium'
          ? 'Amnezia Premium'
          : kind === 'subscription'
            ? 'Subscription'
            : 'My Connection',
    );
    setBusy(true);
    setError('');
    try {
      if (kind === 'amnezia_premium') {
        const res = await inspectAmneziaPremium({
          key: clean,
          fetch_account: true,
        });
        if (!res.ok) throw new Error(res.error || t('amnezia.errInspect'));
        const locs = res.meta?.locations || res.info?.available_countries || [];
        setLocations(locs);
        if (locs.length > 0 && locs[0].country_code && !countriesText) {
          setCountriesText(locs[0].country_code.toUpperCase());
        }
        setPreviewSummary(`${locs.length} ${t('wizard.locationsFound')}`);
      } else {
        const res = await previewWizard(clean).catch(() => null);
        if (res && typeof res.node_count === 'number') {
          setPreviewSummary(`${res.node_count} ${t('outbounds.nodes')}`);
        } else {
          setPreviewSummary(kind);
        }
      }
      setStep(2);
    } catch (err) {
      setError(err instanceof Error ? err.message : t('wizard.errUnknown'));
    } finally {
      setBusy(false);
    }
  };

  const toggleCountry = (cc: string) => {
    const cur = validateAmneziaCountries(countriesText).countries;
    const up = cc.toUpperCase();
    const idx = cur.indexOf(up);
    if (idx >= 0) {
      cur.splice(idx, 1);
    } else if (cur.length < MAX_AMNEZIA_COUNTRIES) {
      cur.push(up);
    } else {
      pushToast(
        t('amnezia.countryLimit', { max: MAX_AMNEZIA_COUNTRIES }),
        'warn',
      );
      return;
    }
    setCountriesText(cur.join(', '));
  };

  const toggleList = (name: string) => {
    setSelectedLists((prev) =>
      prev.includes(name) ? prev.filter((x) => x !== name) : [...prev, name],
    );
  };

  const handleApply = async () => {
    const cleanName = sourceName.trim() || 'Connection';
    const srcId = `src_${Date.now().toString(36)}`;
    const secId = `sec_${Date.now().toString(36)}`;
    const cleanInput = rawInput.trim();
    const payload: Partial<OutboundSource> = {
      id: srcId,
      enabled: true,
      name: cleanName,
      source_type: detectedType,
    };

    if (detectedType === 'subscription') {
      payload.subscription_urls = [cleanInput];
    } else if (detectedType === 'proxy_links') {
      payload.proxy_links = validateProxyList(cleanInput).valid;
    } else if (detectedType === 'amnezia_config') {
      payload.amnezia_conf_text = cleanInput;
    } else if (detectedType === 'amnezia_premium') {
      const check = validateAmneziaCountries(countriesText);
      if (!check.ok) {
        setError(check.error);
        return;
      }
      payload.amnezia_premium_key = cleanInput;
      payload.amnezia_premium_protocol = 'auto';
      payload.amnezia_premium_countries = check.countries;
    }

    setBusy(true);
    setError('');
    try {
      await saveSource(payload);
      await saveSection({
        id: secId,
        enabled: true,
        label: cleanName,
        connection_type: 'proxy',
        outbound_source_refs: [srcId],
        community_lists: selectedLists,
      });
      pushToast(t('wizard.done'), 'ok');
      setStep(3);
    } catch (err) {
      setError(err instanceof Error ? err.message : t('outbounds.errSave'));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.wizard')}</h1>
        <Badge tone="accent">{step} / 3</Badge>
      </div>

      <Card>
        <div class={styles.body}>
          {error && <div class={styles.errorBox}>{error}</div>}

          {step === 1 && (
            <>
              <p class={styles.muted}>{t('wizard.step1Desc')}</p>
              <textarea
                class={styles.textarea}
                rows={5}
                placeholder="https://... | vless://... | vpn://... | [Interface]..."
                value={rawInput}
                onInput={(ev) =>
                  setRawInput((ev.target as HTMLTextAreaElement).value)
                }
              />
              <div class={styles.row}>
                <Button
                  variant="primary"
                  disabled={busy}
                  onClick={() => void handleInspect()}
                >
                  {busy ? t('app.loading') : t('wizard.next')}
                </Button>
              </div>
            </>
          )}

          {step === 2 && (
            <>
              <div class={styles.row}>
                <Badge tone="ok">{detectedType}</Badge>
                {previewSummary && (
                  <span class={styles.muted}>{previewSummary}</span>
                )}
              </div>

              <label class={styles.field}>
                <span>{t('outbounds.name')}</span>
                <Input
                  value={sourceName}
                  onInput={(ev) =>
                    setSourceName((ev.target as HTMLInputElement).value)
                  }
                />
              </label>

              {detectedType === 'amnezia_premium' && (
                <div class={styles.field}>
                  <span>
                    {t('amnezia.countriesLabel', { max: MAX_AMNEZIA_COUNTRIES })}
                  </span>
                  <Input
                    value={countriesText}
                    placeholder="DE"
                    onInput={(ev) =>
                      setCountriesText((ev.target as HTMLInputElement).value)
                    }
                  />
                  {locations.length > 0 && (
                    <div class={styles.chipGrid}>
                      {locations.slice(0, 24).map((loc) => {
                        const cc = String(loc.country_code || '')
                          .trim()
                          .toUpperCase();
                        if (!cc) return null;
                        const active = validateAmneziaCountries(
                          countriesText,
                        ).countries.includes(cc);
                        return (
                          <button
                            key={cc}
                            type="button"
                            class={`${styles.chip} ${active ? styles.chipActive : ''}`}
                            onClick={() => toggleCountry(cc)}
                          >
                            {loc.country_name ? `${cc} (${loc.country_name})` : cc}
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}

              <div class={styles.field}>
                <span>{t('sections.communityLists')}</span>
                <div class={styles.chipGrid}>
                  {[...DEFAULT_PRESET_LISTS, ...EXTRA_PRESET_LISTS].map(
                    (name) => {
                      const active = selectedLists.includes(name);
                      return (
                        <button
                          key={name}
                          type="button"
                          class={`${styles.chip} ${active ? styles.chipActive : ''}`}
                          onClick={() => toggleList(name)}
                        >
                          {name}.trs
                        </button>
                      );
                    },
                  )}
                </div>
              </div>

              <div class={styles.row}>
                <Button onClick={() => setStep(1)} disabled={busy}>
                  {t('wizard.back')}
                </Button>
                <Button
                  variant="primary"
                  disabled={busy}
                  onClick={() => void handleApply()}
                >
                  {busy ? t('app.loading') : t('wizard.apply')}
                </Button>
              </div>
            </>
          )}

          {step === 3 && (
            <div class={styles.doneBox}>
              <strong>{t('wizard.done')}</strong>
              <div class={styles.row}>
                <a href="/v2/">{t('nav.dashboard')}</a>
                <a href="/v2/sections">{t('nav.sections')}</a>
                <a href="/v2/outbounds">{t('nav.outbounds')}</a>
              </div>
            </div>
          )}
        </div>
      </Card>
    </div>
  );
}
