import { useState } from 'preact/hooks';
import type {
  BalancerItem,
  OutboundSource,
  RoutingSection,
} from '../../api/types';
import { Button } from '../../components/Button';
import { Input, Select, Tabs, Toggle } from '../../components/Controls';
import { Modal } from '../../components/Modal';
import { t } from '../../i18n';
import {
  isValidCidr,
  isValidDomain,
  isValidIp,
  parseMultilineList,
} from '../../validators/network';
import styles from './SectionsPage.module.css';

const COMMUNITY_LIST_PRESETS = [
  'russia_inside',
  'russia_outside',
  'youtube',
  'discord',
  'telegram',
  'twitter',
  'instagram',
  'facebook',
  'netflix',
  'spotify',
  'cloudflare',
  'openai',
];

function makeSectionId(): string {
  return `sec_${Date.now().toString(36)}`;
}

export function SectionEditorModal({
  open,
  initial,
  sources,
  balancers,
  onClose,
  onSave,
}: {
  open: boolean;
  initial: RoutingSection | null;
  sources: OutboundSource[];
  balancers: BalancerItem[];
  onClose: () => void;
  onSave: (payload: Partial<RoutingSection>) => Promise<void>;
}) {
  const [tab, setTab] = useState('general');
  const [label, setLabel] = useState(initial?.label || initial?.name || '');
  const [enabled, setEnabled] = useState(initial ? initial.enabled : true);
  const [connectionType, setConnectionType] = useState(
    initial?.connection_type || 'proxy',
  );
  const [sourceRefs, setSourceRefs] = useState<string[]>(
    initial?.outbound_source_refs || [],
  );
  const [balancerRefs, setBalancerRefs] = useState<string[]>(
    initial?.balancer_refs || [],
  );
  const [communityLists, setCommunityLists] = useState<string[]>(
    initial?.community_lists || [],
  );
  const [userDomains, setUserDomains] = useState(
    (initial?.user_domains || []).join('\n'),
  );
  const [userSubnets, setUserSubnets] = useState(
    (initial?.user_subnets || []).join('\n'),
  );
  const [excludeDomains, setExcludeDomains] = useState(
    (initial?.exclude_domains || []).join('\n'),
  );
  const [excludeSubnets, setExcludeSubnets] = useState(
    (initial?.exclude_subnets || []).join('\n'),
  );
  const [deviceIps, setDeviceIps] = useState(
    (initial?.fully_routed_ips || []).join('\n'),
  );
  const [excludeDeviceIps, setExcludeDeviceIps] = useState(
    (initial?.excluded_ips || []).join('\n'),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const toggleItem = (
    list: string[],
    setter: (next: string[]) => void,
    item: string,
  ) => {
    setter(
      list.includes(item) ? list.filter((x) => x !== item) : [...list, item],
    );
  };

  const handleSubmit = async () => {
    const cleanLabel = label.trim();
    if (!cleanLabel) {
      setError(t('sections.errNameRequired'));
      setTab('general');
      return;
    }

    const doms = parseMultilineList(userDomains);
    const badDom = doms.find((d) => !isValidDomain(d));
    if (badDom) {
      setError(`${t('sections.errBadDomain')}: ${badDom}`);
      setTab('lists');
      return;
    }

    const subs = parseMultilineList(userSubnets);
    const badSub = subs.find((s) => !isValidCidr(s) && !isValidIp(s));
    if (badSub) {
      setError(`${t('sections.errBadSubnet')}: ${badSub}`);
      setTab('lists');
      return;
    }

    const exDoms = parseMultilineList(excludeDomains);
    const badExDom = exDoms.find((d) => !isValidDomain(d));
    if (badExDom) {
      setError(`${t('sections.errBadDomain')}: ${badExDom}`);
      setTab('exclusions');
      return;
    }

    const exSubs = parseMultilineList(excludeSubnets);
    const badExSub = exSubs.find((s) => !isValidCidr(s) && !isValidIp(s));
    if (badExSub) {
      setError(`${t('sections.errBadSubnet')}: ${badExSub}`);
      setTab('exclusions');
      return;
    }

    const devIps = parseMultilineList(deviceIps);
    const badDev = devIps.find((s) => !isValidIp(s) && !isValidCidr(s));
    if (badDev) {
      setError(`${t('sections.errBadSubnet')}: ${badDev}`);
      setTab('exclusions');
      return;
    }

    const exDevIps = parseMultilineList(excludeDeviceIps);
    const badExDev = exDevIps.find((s) => !isValidIp(s) && !isValidCidr(s));
    if (badExDev) {
      setError(`${t('sections.errBadSubnet')}: ${badExDev}`);
      setTab('exclusions');
      return;
    }

    setError('');
    setSaving(true);
    try {
      await onSave({
        id: initial?.id || makeSectionId(),
        label: cleanLabel,
        enabled,
        connection_type: connectionType,
        outbound_source_refs: sourceRefs,
        balancer_refs: balancerRefs,
        community_lists: communityLists,
        user_domains: doms,
        user_subnets: subs,
        exclude_domains: exDoms,
        exclude_subnets: exSubs,
        fully_routed_ips: devIps,
        excluded_ips: exDevIps,
      });
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : t('sections.errSave'));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={open}
      title={initial ? t('sections.editTitle') : t('sections.newTitle')}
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
      <div class={styles.modalBody}>
        <Tabs
          activeId={tab}
          onSelect={setTab}
          items={[
            { id: 'general', label: t('sections.tabGeneral') },
            { id: 'lists', label: t('sections.tabLists') },
            { id: 'exclusions', label: t('sections.tabExclusions') },
          ]}
        />

        {error && <div class={styles.errorBox}>{error}</div>}

        {tab === 'general' && (
          <div class={styles.formGrid}>
            <label class={styles.field}>
              <span>{t('sections.name')}</span>
              <Input
                value={label}
                onInput={(ev) => setLabel((ev.target as HTMLInputElement).value)}
              />
            </label>

            <label class={styles.field}>
              <span>{t('sections.mode')}</span>
              <Select
                value={connectionType}
                onChange={(ev) =>
                  setConnectionType((ev.target as HTMLSelectElement).value)
                }
              >
                <option value="proxy">proxy</option>
                <option value="direct">direct</option>
                <option value="block">block</option>
                <option value="interface">interface</option>
              </Select>
            </label>

            <Toggle
              checked={enabled}
              onChange={setEnabled}
              label={t('sections.enabled')}
            />

            {connectionType === 'proxy' && (
              <>
                <div class={styles.field}>
                  <span>{t('nav.outbounds')}</span>
                  <div class={styles.chipGrid}>
                    {sources.length === 0 ? (
                      <span class={styles.muted}>{t('outbounds.empty')}</span>
                    ) : (
                      sources.map((src) => {
                        const active = sourceRefs.includes(src.id);
                        return (
                          <button
                            key={src.id}
                            type="button"
                            class={`${styles.chip} ${active ? styles.chipActive : ''}`}
                            onClick={() =>
                              toggleItem(sourceRefs, setSourceRefs, src.id)
                            }
                          >
                            {src.name || src.id}
                          </button>
                        );
                      })
                    )}
                  </div>
                </div>

                {balancers.length > 0 && (
                  <div class={styles.field}>
                    <span>{t('nav.balancers')}</span>
                    <div class={styles.chipGrid}>
                      {balancers.map((bal) => {
                        const active = balancerRefs.includes(bal.id);
                        return (
                          <button
                            key={bal.id}
                            type="button"
                            class={`${styles.chip} ${active ? styles.chipActive : ''}`}
                            onClick={() =>
                              toggleItem(balancerRefs, setBalancerRefs, bal.id)
                            }
                          >
                            {bal.name || bal.id}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                )}
              </>
            )}
          </div>
        )}

        {tab === 'lists' && (
          <div class={styles.formGrid}>
            <div class={styles.field}>
              <span>{t('sections.communityLists')}</span>
              <div class={styles.chipGrid}>
                {COMMUNITY_LIST_PRESETS.map((name) => {
                  const active = communityLists.includes(name);
                  return (
                    <button
                      key={name}
                      type="button"
                      class={`${styles.chip} ${active ? styles.chipActive : ''}`}
                      onClick={() =>
                        toggleItem(communityLists, setCommunityLists, name)
                      }
                    >
                      {name}.trs
                    </button>
                  );
                })}
              </div>
            </div>

            <label class={styles.field}>
              <span>{t('sections.userDomains')}</span>
              <textarea
                class={styles.textarea}
                rows={4}
                placeholder="example.com"
                value={userDomains}
                onInput={(ev) =>
                  setUserDomains((ev.target as HTMLTextAreaElement).value)
                }
              />
            </label>

            <label class={styles.field}>
              <span>{t('sections.userSubnets')}</span>
              <textarea
                class={styles.textarea}
                rows={4}
                placeholder="203.0.113.0/24"
                value={userSubnets}
                onInput={(ev) =>
                  setUserSubnets((ev.target as HTMLTextAreaElement).value)
                }
              />
            </label>
          </div>
        )}

        {tab === 'exclusions' && (
          <div class={styles.formGrid}>
            <label class={styles.field}>
              <span>{t('sections.excludeDomains')}</span>
              <textarea
                class={styles.textarea}
                rows={3}
                value={excludeDomains}
                onInput={(ev) =>
                  setExcludeDomains((ev.target as HTMLTextAreaElement).value)
                }
              />
            </label>

            <label class={styles.field}>
              <span>{t('sections.excludeSubnets')}</span>
              <textarea
                class={styles.textarea}
                rows={3}
                value={excludeSubnets}
                onInput={(ev) =>
                  setExcludeSubnets((ev.target as HTMLTextAreaElement).value)
                }
              />
            </label>

            <label class={styles.field}>
              <span>{t('sections.deviceIps')}</span>
              <textarea
                class={styles.textarea}
                rows={3}
                value={deviceIps}
                onInput={(ev) =>
                  setDeviceIps((ev.target as HTMLTextAreaElement).value)
                }
              />
            </label>

            <label class={styles.field}>
              <span>{t('sections.excludeDeviceIps')}</span>
              <textarea
                class={styles.textarea}
                rows={3}
                value={excludeDeviceIps}
                onInput={(ev) =>
                  setExcludeDeviceIps((ev.target as HTMLTextAreaElement).value)
                }
              />
            </label>
          </div>
        )}
      </div>
    </Modal>
  );
}
