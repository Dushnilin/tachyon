import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  getStore,
  resetSettings,
  saveSettings,
  updateAuthCredentials,
} from '../../api/client';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Select, Tabs, Toggle } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { setLocale, t, type Locale } from '../../i18n';
import {
  BUILTIN_THEMES,
  FONT_MONO_PRESETS,
  FONT_SANS_PRESETS,
  FONT_SIZE_PRESETS,
  type FontMonoPresetId,
  type FontSansPresetId,
  type FontSizePresetId,
  type ThemeAutoMode,
} from '../../theme/catalog';
import {
  applyThemeAndTypography,
  bgAnimation,
  fontMono,
  fontSans,
  fontSize,
  setBgAnimationEnabled,
  setFontSizePreset,
  setThemeId,
  setThemeMode,
  themeId,
  themeMode,
} from '../../theme/manager';
import { isValidDnsServer } from '../../validators/network';
import styles from './SettingsPage.module.css';

export function SettingsPage() {
  const [tab, setTab] = useState('network');
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);

  const [dnsType, setDnsType] = useState('doh');
  const [dnsServer, setDnsServer] = useState('');
  const [fakeipEnabled, setFakeipEnabled] = useState(true);
  const [ipv6Enabled, setIpv6Enabled] = useState(false);
  const [dnsHijack, setDnsHijack] = useState(true);

  const [updateChannel, setUpdateChannel] = useState('auto');
  const [autoUpdateLists, setAutoUpdateLists] = useState(true);
  const [listInterval, setListInterval] = useState('1d');

  const [lang, setLang] = useState<Locale>('ru');
  const [routerName, setRouterName] = useState('');
  const [listenPort, setListenPort] = useState('1680');

  const [authEnabled, setAuthEnabled] = useState(false);
  const [authModeVal, setAuthModeVal] = useState('password');
  const [authUsername, setAuthUsername] = useState('admin');
  const [authPassword, setAuthPassword] = useState('');

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const store = await getStore();
      const s = (store.settings || {}) as Record<string, unknown>;
      setDnsType(String(s.dns_type || 'doh'));
      setDnsServer(String(s.dns_server || ''));
      setFakeipEnabled(s.fakeip_enabled !== false);
      setIpv6Enabled(Boolean(s.ipv6_enabled));
      setDnsHijack(s.dns_hijack !== false);
      setUpdateChannel(String(s.component_update_channel || 'auto'));
      setAutoUpdateLists(s.auto_update_lists !== false);
      setListInterval(String(s.list_update_interval || '1d'));
      setLang(s.lang === 'en' ? 'en' : 'ru');
      setRouterName(String(s.custom_router_name || ''));
      setListenPort(String(s.listen_port || 1680));
      setAuthEnabled(Boolean(s.panel_auth_enabled));
      setAuthModeVal(String(s.panel_auth_mode || 'password'));
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('settings.errLoad'),
        'err',
      );
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const handleSave = async (patch: Record<string, unknown>) => {
    setSaving(true);
    try {
      await saveSettings(patch);
      pushToast(t('settings.saved'), 'ok');
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('settings.errSave'),
        'err',
      );
    } finally {
      setSaving(false);
    }
  };

  const saveNetwork = async () => {
    if (dnsServer.trim() && !isValidDnsServer(dnsServer.trim())) {
      pushToast(t('settings.errBadDns'), 'err');
      return;
    }
    await handleSave({
      dns_type: dnsType,
      dns_server: dnsServer.trim(),
      fakeip_enabled: fakeipEnabled,
      ipv6_enabled: ipv6Enabled,
      dns_hijack: dnsHijack,
    });
  };

  const saveUpdates = async () => {
    await handleSave({
      component_update_channel: updateChannel,
      auto_update_lists: autoUpdateLists,
      list_update_interval: listInterval,
    });
  };

  const savePanel = async () => {
    const port = Number(listenPort);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      pushToast(t('settings.errBadPort'), 'err');
      return;
    }
    setLocale(lang);
    await handleSave({
      lang,
      custom_router_name: routerName.trim(),
      listen_port: port,
    });
  };

  const saveAuth = async () => {
    setSaving(true);
    try {
      await updateAuthCredentials({
        enabled: authEnabled,
        mode: authModeVal,
        username: authModeVal === 'userpass' ? authUsername.trim() : undefined,
        password: authPassword || undefined,
      });
      setAuthPassword('');
      pushToast(t('settings.saved'), 'ok');
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('settings.errSave'),
        'err',
      );
    } finally {
      setSaving(false);
    }
  };

  const handleReset = async () => {
    if (!window.confirm(t('settings.confirmReset'))) return;
    setSaving(true);
    try {
      await resetSettings();
      pushToast(t('settings.resetDone'), 'ok');
      await load();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('settings.errSave'),
        'err',
      );
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.settings')}</h1>
        <Button size="sm" variant="danger" onClick={() => void handleReset()}>
          {t('settings.reset')}
        </Button>
      </div>

      <Card>
        <div class={styles.body}>
          <Tabs
            activeId={tab}
            onSelect={setTab}
            items={[
              { id: 'network', label: t('settings.tabNetwork') },
              { id: 'updates', label: t('settings.tabUpdates') },
              { id: 'panel', label: t('settings.tabPanel') },
              { id: 'appearance', label: t('settings.tabAppearance') },
            ]}
          />

          {loading ? (
            <p class={styles.muted}>{t('app.loading')}</p>
          ) : tab === 'network' ? (
            <div class={styles.form}>
              <label class={styles.field}>
                <span>{t('settings.dnsType')}</span>
                <Select
                  value={dnsType}
                  onChange={(ev) =>
                    setDnsType((ev.target as HTMLSelectElement).value)
                  }
                >
                  <option value="doh">DoH (HTTPS)</option>
                  <option value="dot">DoT (TLS)</option>
                  <option value="udp">UDP</option>
                  <option value="tcp">TCP</option>
                </Select>
              </label>

              <label class={styles.field}>
                <span>{t('settings.dnsServer')}</span>
                <Input
                  value={dnsServer}
                  placeholder="https://1.1.1.1/dns-query"
                  onInput={(ev) =>
                    setDnsServer((ev.target as HTMLInputElement).value)
                  }
                />
              </label>

              <Toggle
                checked={fakeipEnabled}
                onChange={setFakeipEnabled}
                label={t('settings.fakeip')}
              />
              <Toggle
                checked={ipv6Enabled}
                onChange={setIpv6Enabled}
                label={t('settings.ipv6')}
              />
              <Toggle
                checked={dnsHijack}
                onChange={setDnsHijack}
                label={t('settings.dnsHijack')}
              />

              <div class={styles.footerRow}>
                <Button
                  variant="primary"
                  disabled={saving}
                  onClick={() => void saveNetwork()}
                >
                  {t('app.save')}
                </Button>
              </div>
            </div>
          ) : tab === 'updates' ? (
            <div class={styles.form}>
              <label class={styles.field}>
                <span>{t('settings.updateChannel')}</span>
                <Select
                  value={updateChannel}
                  onChange={(ev) =>
                    setUpdateChannel((ev.target as HTMLSelectElement).value)
                  }
                >
                  <option value="auto">{t('updates.channelAuto')}</option>
                  <option value="stable">{t('updates.channelStable')}</option>
                  <option value="beta">{t('updates.channelBeta')}</option>
                </Select>
                <span class={styles.hint}>{t('updates.channelHint')}</span>
              </label>

              <Toggle
                checked={autoUpdateLists}
                onChange={setAutoUpdateLists}
                label={t('settings.autoUpdateLists')}
              />

              <label class={styles.field}>
                <span>{t('settings.listInterval')}</span>
                <Select
                  value={listInterval}
                  onChange={(ev) =>
                    setListInterval((ev.target as HTMLSelectElement).value)
                  }
                >
                  <option value="6h">6h</option>
                  <option value="12h">12h</option>
                  <option value="1d">1d</option>
                  <option value="3d">3d</option>
                  <option value="1w">1w</option>
                </Select>
              </label>

              <div class={styles.footerRow}>
                <Button
                  variant="primary"
                  disabled={saving}
                  onClick={() => void saveUpdates()}
                >
                  {t('app.save')}
                </Button>
              </div>
            </div>
          ) : tab === 'panel' ? (
            <div class={styles.form}>
              <label class={styles.field}>
                <span>{t('app.language')}</span>
                <Select
                  value={lang}
                  onChange={(ev) =>
                    setLang(
                      (ev.target as HTMLSelectElement).value === 'en'
                        ? 'en'
                        : 'ru',
                    )
                  }
                >
                  <option value="ru">Русский</option>
                  <option value="en">English</option>
                </Select>
              </label>

              <label class={styles.field}>
                <span>{t('settings.routerName')}</span>
                <Input
                  value={routerName}
                  placeholder="Tachyon Router"
                  onInput={(ev) =>
                    setRouterName((ev.target as HTMLInputElement).value)
                  }
                />
              </label>

              <label class={styles.field}>
                <span>{t('settings.listenPort')}</span>
                <Input
                  value={listenPort}
                  onInput={(ev) =>
                    setListenPort((ev.target as HTMLInputElement).value)
                  }
                />
              </label>

              <div class={styles.footerRow}>
                <Button
                  variant="primary"
                  disabled={saving}
                  onClick={() => void savePanel()}
                >
                  {t('app.save')}
                </Button>
              </div>

              <hr class={styles.divider} />

              <Toggle
                checked={authEnabled}
                onChange={setAuthEnabled}
                label={t('settings.authEnabled')}
              />

              <label class={styles.field}>
                <span>{t('settings.authMode')}</span>
                <Select
                  value={authModeVal}
                  onChange={(ev) =>
                    setAuthModeVal((ev.target as HTMLSelectElement).value)
                  }
                >
                  <option value="password">Password</option>
                  <option value="userpass">Username + Password</option>
                </Select>
              </label>

              {authModeVal === 'userpass' && (
                <label class={styles.field}>
                  <span>{t('auth.username')}</span>
                  <Input
                    value={authUsername}
                    onInput={(ev) =>
                      setAuthUsername((ev.target as HTMLInputElement).value)
                    }
                  />
                </label>
              )}

              <label class={styles.field}>
                <span>{t('auth.password')}</span>
                <Input
                  type="password"
                  value={authPassword}
                  onInput={(ev) =>
                    setAuthPassword((ev.target as HTMLInputElement).value)
                  }
                />
              </label>

              <div class={styles.footerRow}>
                <Button disabled={saving} onClick={() => void saveAuth()}>
                  {t('settings.saveAuth')}
                </Button>
              </div>
            </div>
          ) : (
            <div class={styles.form}>
              <label class={styles.field}>
                <span>{t('app.theme')}</span>
                <Select
                  value={themeId.value}
                  onChange={(ev) =>
                    setThemeId((ev.target as HTMLSelectElement).value)
                  }
                >
                  {BUILTIN_THEMES.map((th) => (
                    <option key={th.id} value={th.id}>
                      {th.name}
                    </option>
                  ))}
                </Select>
              </label>

              <label class={styles.field}>
                <span>{t('settings.themeMode')}</span>
                <Select
                  value={themeMode.value}
                  onChange={(ev) =>
                    setThemeMode(
                      (ev.target as HTMLSelectElement).value as ThemeAutoMode,
                    )
                  }
                >
                  <option value="manual">{t('app.theme.manual')}</option>
                  <option value="system">{t('app.theme.system')}</option>
                  <option value="schedule">{t('settings.schedule')}</option>
                </Select>
              </label>

              <label class={styles.field}>
                <span>{t('settings.fontSans')}</span>
                <Select
                  value={fontSans.value}
                  onChange={(ev) => {
                    fontSans.value = (ev.target as HTMLSelectElement)
                      .value as FontSansPresetId;
                    applyThemeAndTypography();
                  }}
                >
                  {FONT_SANS_PRESETS.map((p) => (
                    <option key={p.id} value={p.id}>
                      {lang === 'ru' ? p.labelRu : p.labelEn}
                    </option>
                  ))}
                </Select>
              </label>

              <label class={styles.field}>
                <span>{t('settings.fontMono')}</span>
                <Select
                  value={fontMono.value}
                  onChange={(ev) => {
                    fontMono.value = (ev.target as HTMLSelectElement)
                      .value as FontMonoPresetId;
                    applyThemeAndTypography();
                  }}
                >
                  {FONT_MONO_PRESETS.map((p) => (
                    <option key={p.id} value={p.id}>
                      {lang === 'ru' ? p.labelRu : p.labelEn}
                    </option>
                  ))}
                </Select>
              </label>

              <label class={styles.field}>
                <span>{t('settings.fontSize')}</span>
                <Select
                  value={fontSize.value}
                  onChange={(ev) =>
                    setFontSizePreset(
                      (ev.target as HTMLSelectElement).value as FontSizePresetId,
                    )
                  }
                >
                  {FONT_SIZE_PRESETS.map((p) => (
                    <option key={p.id} value={p.id}>
                      {lang === 'ru' ? p.labelRu : p.labelEn}
                    </option>
                  ))}
                </Select>
              </label>

              <Toggle
                checked={bgAnimation.value}
                onChange={setBgAnimationEnabled}
                label={t('settings.bgAnimation')}
              />
            </div>
          )}
        </div>
      </Card>
    </div>
  );
}
