import { useCallback, useEffect, useState } from 'preact/hooks';
import {
  cancelWarpAutoScan,
  getStreamSettings,
  getStreamStatus,
  getTvSkipStatus,
  getWarpAutoStatus,
  resetWarpAuto,
  runWarpAutoScan,
  saveStreamSettings,
  saveTvSkipSettings,
  streamAction,
  tvSkipAction,
} from '../../api/client';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Input, Toggle } from '../../components/Controls';
import { pushToast } from '../../components/toastStore';
import { t } from '../../i18n';
import { maskPrivateText } from '../../state/privacy';
import styles from '../sections/SectionsPage.module.css';

function isRunning(obj: Record<string, unknown> | null): boolean {
  if (!obj) return false;
  if (obj.running === true || obj.active === true) return true;
  const status = String(obj.status || obj.state || '').toLowerCase();
  return status === 'running' || status === 'active' || status === 'ok';
}

export function StudioDeckPage() {
  const [streamStatus, setStreamStatus] = useState<Record<
    string,
    unknown
  > | null>(null);
  const [streamEnabled, setStreamEnabled] = useState(false);
  const [streamPort, setStreamPort] = useState('');

  const [tvStatus, setTvStatus] = useState<Record<string, unknown> | null>(
    null,
  );
  const [tvEnabled, setTvEnabled] = useState(false);

  const [warpStatus, setWarpStatus] = useState<Record<string, unknown> | null>(
    null,
  );
  const [warpSourceId, setWarpSourceId] = useState('');
  const [busy, setBusy] = useState<string | null>(null);

  const loadAll = useCallback(async () => {
    const [stRes, stSetRes, tvRes, warpRes] = await Promise.allSettled([
      getStreamStatus(),
      getStreamSettings(),
      getTvSkipStatus(),
      getWarpAutoStatus(warpSourceId.trim() || undefined),
    ]);
    if (stRes.status === 'fulfilled') setStreamStatus(stRes.value);
    if (stSetRes.status === 'fulfilled') {
      const s = stSetRes.value;
      setStreamEnabled(Boolean(s.enabled));
      if (s.port !== undefined) setStreamPort(String(s.port));
      else if (s.listen_port !== undefined)
        setStreamPort(String(s.listen_port));
    }
    if (tvRes.status === 'fulfilled') {
      setTvStatus(tvRes.value);
      setTvEnabled(Boolean(tvRes.value.enabled));
    }
    if (warpRes.status === 'fulfilled') setWarpStatus(warpRes.value);
  }, [warpSourceId]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const exec = async (key: string, fn: () => Promise<unknown>) => {
    setBusy(key);
    try {
      await fn();
      pushToast(t('studio.actionDone'), 'ok');
      await loadAll();
    } catch (err) {
      pushToast(
        err instanceof Error ? err.message : t('common.error'),
        'err',
      );
    } finally {
      setBusy(null);
    }
  };

  return (
    <div class={styles.wrap}>
      <div class={styles.header}>
        <h1 class={styles.title}>{t('nav.studio')}</h1>
        <Button onClick={() => void loadAll()}>{t('outbounds.refresh')}</Button>
      </div>

      <Card
        title="Tachyon Stream"
        actions={
          <Badge tone={isRunning(streamStatus) ? 'ok' : 'neutral'}>
            {isRunning(streamStatus)
              ? t('dashboard.coreRunning')
              : t('dashboard.coreStopped')}
          </Badge>
        }
      >
        <div class={styles.formGrid}>
          <div class={styles.rowActions}>
            <Button
              disabled={busy === 'stream'}
              onClick={() => void exec('stream', () => streamAction('start'))}
            >
              {t('dashboard.start')}
            </Button>
            <Button
              disabled={busy === 'stream'}
              onClick={() => void exec('stream', () => streamAction('stop'))}
            >
              {t('dashboard.stop')}
            </Button>
            <Button
              disabled={busy === 'stream'}
              onClick={() => void exec('stream', () => streamAction('restart'))}
            >
              {t('dashboard.restart')}
            </Button>
          </div>
          <Toggle
            checked={streamEnabled}
            onChange={setStreamEnabled}
            label={t('sections.enabled')}
          />
          <label class={styles.field}>
            <span>{t('servers.listenPort')}</span>
            <Input
              type="number"
              value={streamPort}
              onInput={(ev) =>
                setStreamPort((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <div class={styles.rowActions}>
            <Button
              variant="primary"
              disabled={busy === 'stream-save'}
              onClick={() =>
                void exec('stream-save', () =>
                  saveStreamSettings({
                    enabled: streamEnabled,
                    port: Number.parseInt(streamPort, 10) || undefined,
                  }),
                )
              }
            >
              {t('app.save')}
            </Button>
          </div>
        </div>
      </Card>

      <Card
        title="TV Skip"
        actions={
          <Badge tone={isRunning(tvStatus) ? 'ok' : 'neutral'}>
            {isRunning(tvStatus)
              ? t('dashboard.coreRunning')
              : t('dashboard.coreStopped')}
          </Badge>
        }
      >
        <div class={styles.formGrid}>
          <div class={styles.rowActions}>
            <Button
              disabled={busy === 'tv'}
              onClick={() => void exec('tv', () => tvSkipAction('start'))}
            >
              {t('dashboard.start')}
            </Button>
            <Button
              disabled={busy === 'tv'}
              onClick={() => void exec('tv', () => tvSkipAction('stop'))}
            >
              {t('dashboard.stop')}
            </Button>
            <Button
              disabled={busy === 'tv'}
              onClick={() => void exec('tv', () => tvSkipAction('restart'))}
            >
              {t('dashboard.restart')}
            </Button>
          </div>
          <Toggle
            checked={tvEnabled}
            onChange={(next) => {
              setTvEnabled(next);
              void exec('tv-save', () => saveTvSkipSettings({ enabled: next }));
            }}
            label={t('sections.enabled')}
          />
        </div>
      </Card>

      <Card
        title="WARP Auto"
        actions={
          <Badge tone={warpStatus?.scanning ? 'warn' : 'neutral'}>
            {warpStatus?.scanning
              ? t('studio.scanning')
              : String(warpStatus?.status || warpStatus?.state || 'idle')}
          </Badge>
        }
      >
        <div class={styles.formGrid}>
          <label class={styles.field}>
            <span>{t('studio.sourceId')}</span>
            <Input
              placeholder="source_id"
              value={warpSourceId}
              onInput={(ev) =>
                setWarpSourceId((ev.target as HTMLInputElement).value)
              }
            />
          </label>
          <div class={styles.rowActions}>
            <Button
              variant="primary"
              disabled={busy === 'warp-scan'}
              onClick={() =>
                void exec('warp-scan', () =>
                  runWarpAutoScan({
                    id: warpSourceId.trim() || undefined,
                    async: true,
                  }),
                )
              }
            >
              {t('studio.scan')}
            </Button>
            <Button
              disabled={busy === 'warp-cancel'}
              onClick={() =>
                void exec('warp-cancel', () =>
                  cancelWarpAutoScan(warpSourceId.trim() || undefined),
                )
              }
            >
              {t('app.cancel')}
            </Button>
            <Button
              variant="danger"
              disabled={busy === 'warp-reset'}
              onClick={() =>
                void exec('warp-reset', () =>
                  resetWarpAuto(warpSourceId.trim() || undefined),
                )
              }
            >
              {t('parental.reset')}
            </Button>
          </div>
          {warpStatus && (
            <textarea
              class={styles.textarea}
              rows={8}
              readOnly
              value={maskPrivateText(JSON.stringify(warpStatus, null, 2))}
            />
          )}
        </div>
      </Card>
    </div>
  );
}
