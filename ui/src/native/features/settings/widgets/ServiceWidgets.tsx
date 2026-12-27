/* @tachyon-full-only:start */
import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import { tr } from '../../../i18n';
import { appStore } from '../../../store/appStore';
import { draftStore } from '../../../store/draftStore';
import { showToast } from '../../../store/toastStore';

export function StreamPanelWidget() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [port, setPort] = useState('8090');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.stream.status();
      setStatus(resp);
      if (resp.port !== undefined) setPort(String(resp.port));
    } catch {
      setStatus(null);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const runAction = async (action: string) => {
    setBusy(true);
    try {
      await endpoints.stream.action({ action });
      await load();
      showToast(tr(`Действие выполнено: ${action}`, `Action done: ${action}`), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка Tachyon Stream', 'Tachyon Stream error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const savePort = async () => {
    setBusy(true);
    try {
      await endpoints.stream.saveSettings({ port: Number(port) || 8090 });
      await load();
      showToast(tr('Настройки Stream сохранены', 'Stream settings saved'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка сохранения', 'Save failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const installed = Boolean(status?.installed);
  const running = Boolean(status?.running);

  return (
    <div class="tachyon-stream-card">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <div class="tachyon-stream-tags">
          <span class="tachyon-stream-tag">
            {installed ? tr('Установлен', 'Installed') : tr('Не установлен', 'Not installed')}
          </span>
          <span class="tachyon-stream-tag">
            {running ? tr('Запущен', 'Running') : tr('Остановлен', 'Stopped')}
          </span>
        </div>
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
          {!installed ? (
            <button type="button" class="btn btn-sm btn-primary" disabled={busy} onClick={() => void runAction('install')}>
              {tr('Установить', 'Install')}
            </button>
          ) : (
            <>
              <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction(running ? 'stop' : 'start')}>
                {running ? tr('Остановить', 'Stop') : tr('Запустить', 'Start')}
              </button>
              <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('restart')}>
                {tr('Перезапустить', 'Restart')}
              </button>
            </>
          )}
        </div>
      </div>
      <div class="tachyon-stream-settings-grid">
        <div class="ty-row" style={{ gap: '8px' }}>
          <input
            type="number"
            class="ty-input ty-tabnum"
            value={port}
            min={1}
            max={65535}
            aria-label={tr('Порт Stream', 'Stream port')}
            onInput={(e) => setPort((e.currentTarget as HTMLInputElement).value)}
          />
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void savePort()}>
            {tr('Сохранить порт', 'Save port')}
          </button>
        </div>
      </div>
    </div>
  );
}

interface TvDevice {
  id: string;
  name?: string;
  ip?: string;
  enabled?: boolean;
}

export function TvSkipPanelWidget() {
  const [status, setStatus] = useState<Record<string, unknown> | null>(null);
  const [devices, setDevices] = useState<TvDevice[]>([]);
  const [pairCode, setPairCode] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.tvSkip.status();
      setStatus(resp);
      setDevices(Array.isArray(resp.devices) ? (resp.devices as TvDevice[]) : []);
    } catch {
      setStatus(null);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const runAction = async (action: string) => {
    setBusy(true);
    try {
      await endpoints.tvSkip.action({ action });
      await load();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка TV Skip', 'TV Skip error'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const pair = async () => {
    if (!pairCode.trim()) return;
    setBusy(true);
    try {
      await endpoints.tvSkip.pair({ code: pairCode.trim() });
      setPairCode('');
      await load();
      showToast(tr('Устройство привязано', 'Device paired'), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка привязки', 'Pairing failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const running = Boolean(status?.running);

  return (
    <div class="tachyon-stream-card">
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <span class="tachyon-stream-tag">
          {running ? tr('Запущен', 'Running') : tr('Остановлен', 'Stopped')}
        </span>
        <div class="ty-row" style={{ gap: '6px' }}>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction(running ? 'stop' : 'start')}>
            {running ? tr('Остановить', 'Stop') : tr('Запустить', 'Start')}
          </button>
          <button type="button" class="btn btn-sm" disabled={busy} onClick={() => void runAction('restart')}>
            {tr('Перезапустить', 'Restart')}
          </button>
        </div>
      </div>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          value={pairCode}
          placeholder={tr('Код сопряжения Smart TV…', 'Smart TV pairing code…')}
          onInput={(e) => setPairCode((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm btn-primary" disabled={busy || !pairCode.trim()} onClick={() => void pair()}>
          {tr('Привязать ТВ', 'Pair TV')}
        </button>
      </div>
      {devices.length > 0 && (
        <div class="ty-stack">
          {devices.map((d) => (
            <div key={d.id} class="tachyon-stream-endpoint">
              <span style={{ fontSize: '12.5px' }}>{d.name || d.ip || d.id}</span>
              <div class="ty-row" style={{ gap: '6px' }}>
                <button
                  type="button"
                  class="btn btn-sm"
                  disabled={busy}
                  onClick={() => void endpoints.tvSkip.toggleDevice({ id: d.id, enabled: !d.enabled }).then(load)}
                >
                  {d.enabled ? tr('Выкл', 'Disable') : tr('Вкл', 'Enable')}
                </button>
                <button
                  type="button"
                  class="btn btn-sm btn-danger"
                  disabled={busy}
                  onClick={() => void endpoints.tvSkip.deleteDevice({ id: d.id }).then(load)}
                >
                  {tr('Удалить', 'Delete')}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function SmartDetectSectionsWidget() {
  const sections = ((appStore.getState().store?.sections ?? []) as Array<{
    id: string;
    label?: string;
    action?: string;
  }>).filter((s) => !['block', 'bypass', 'direct', 'dns', 'desync'].includes(String(s.action ?? '').toLowerCase()));
  const raw = draftStore.getField('settings', 'smart_detect_sections');
  const [selected, setSelected] = useState<string[]>(
    Array.isArray(raw) ? (raw as string[]) : [],
  );

  const update = (next: string[]) => {
    setSelected(next);
    draftStore.setField('settings', 'smart_detect_sections', next);
  };

  const toggle = (id: string) => {
    update(selected.includes(id) ? selected.filter((x) => x !== id) : [...selected, id]);
  };

  return (
    <div class="tachyon-settings-list-card">
      {sections.length === 0 ? (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Нет подходящих прокси-секций.', 'No eligible proxy sections found.')}
        </span>
      ) : (
        sections.map((sec) => (
          <label key={sec.id} class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
            <input
              type="checkbox"
              checked={selected.includes(sec.id)}
              onChange={() => toggle(sec.id)}
            />
            {sec.label || sec.id}
          </label>
        ))
      )}
    </div>
  );
}

interface DetectedDomain {
  domain: string;
  section_id?: string;
  section?: string;
}

export function SmartDetectDomainsWidget() {
  const [domains, setDomains] = useState<DetectedDomain[]>([]);
  const [probeDomain, setProbeDomain] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const resp = await endpoints.smartDetect.status();
      const list = Array.isArray(resp.domains) ? (resp.domains as DetectedDomain[]) : [];
      setDomains(list);
    } catch {
      setDomains([]);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const probe = async () => {
    const dom = probeDomain.trim();
    if (!dom) return;
    setBusy(true);
    try {
      await endpoints.smartDetect.probe({ domain: dom, apply: true });
      setProbeDomain('');
      await load();
      showToast(tr(`Проверка завершена: ${dom}`, `Probe done: ${dom}`), 'success');
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка проверки', 'Probe failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  const remove = async (d: DetectedDomain) => {
    setBusy(true);
    try {
      await endpoints.smartDetect.remove({
        section_id: d.section_id ?? d.section ?? '',
        domain: d.domain,
        exclude: false,
      });
      await load();
    } catch (err) {
      showToast(err instanceof Error ? err.message : tr('Ошибка удаления', 'Remove failed'), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="tachyon-settings-list-card">
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          value={probeDomain}
          placeholder="example.com"
          onInput={(e) => setProbeDomain((e.currentTarget as HTMLInputElement).value)}
        />
        <button type="button" class="btn btn-sm" disabled={busy || !probeDomain.trim()} onClick={() => void probe()}>
          {tr('Проверить домен', 'Probe domain')}
        </button>
      </div>
      {domains.length === 0 ? (
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Автоматически обнаруженных доменов пока нет.', 'No auto-detected domains yet.')}
        </span>
      ) : (
        domains.map((d) => (
          <div key={`${d.section_id ?? ''}-${d.domain}`} class="ty-snapshot-row">
            <span class="mono" style={{ fontSize: '12.5px' }}>
              {d.domain}{' '}
              <span class="ty-muted">→ {d.section || d.section_id || '—'}</span>
            </span>
            <button type="button" class="btn btn-sm btn-danger" disabled={busy} onClick={() => void remove(d)}>
              {tr('Удалить', 'Remove')}
            </button>
          </div>
        ))
      )}
    </div>
  );
}
/* @tachyon-full-only:end */
