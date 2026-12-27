import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { ModalActions } from '../../components/Modal';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';

function isSafeUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:';
  } catch {
    return false;
  }
}

function renderInlineMarkdown(line: string): ComponentChildren[] {
  const parts: ComponentChildren[] = [];
  const tokenRe = /(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\([^)]+\))/g;
  let last = 0;
  let m: RegExpExecArray | null;
  let idx = 0;
  while ((m = tokenRe.exec(line)) !== null) {
    if (m.index > last) parts.push(line.slice(last, m.index));
    const tok = m[0];
    if (tok.startsWith('`') && tok.endsWith('`')) {
      parts.push(
        <code key={`c-${idx++}`} class="mono" style={{ fontSize: '12px', padding: '1px 4px', background: 'var(--hover)', borderRadius: '4px' }}>
          {tok.slice(1, -1)}
        </code>,
      );
    } else if (tok.startsWith('**') && tok.endsWith('**')) {
      parts.push(<strong key={`b-${idx++}`}>{tok.slice(2, -2)}</strong>);
    } else {
      const lm = /^\[([^\]]+)\]\(([^)]+)\)$/.exec(tok);
      if (lm && isSafeUrl(lm[2])) {
        parts.push(
          <a key={`a-${idx++}`} href={lm[2]} target="_blank" rel="noopener noreferrer">
            {lm[1]}
          </a>,
        );
      } else {
        parts.push(tok);
      }
    }
    last = m.index + tok.length;
  }
  if (last < line.length) parts.push(line.slice(last));
  return parts;
}

function renderReleaseMarkdown(body: string): ComponentChildren {
  const lines = body.split(/\r?\n/);
  const nodes: ComponentChildren[] = [];
  let bullets: ComponentChildren[] = [];
  let keyIdx = 0;

  const flushBullets = () => {
    if (bullets.length > 0) {
      nodes.push(
        <ul key={`ul-${keyIdx++}`} style={{ margin: '4px 0', paddingLeft: '18px' }}>
          {bullets}
        </ul>,
      );
      bullets = [];
    }
  };

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    if (!trimmed) {
      flushBullets();
      continue;
    }
    if (/^#{1,3}\s+/.test(trimmed)) {
      flushBullets();
      const text = trimmed.replace(/^#{1,3}\s+/, '');
      nodes.push(
        <div key={`h-${keyIdx++}`} style={{ fontWeight: 600, fontSize: '13.5px', marginTop: '6px' }}>
          {renderInlineMarkdown(text)}
        </div>,
      );
      continue;
    }
    if (/^[-*]\s+/.test(trimmed)) {
      bullets.push(
        <li key={`li-${keyIdx++}`} style={{ fontSize: '12.5px', lineHeight: 1.45 }}>
          {renderInlineMarkdown(trimmed.replace(/^[-*]\s+/, ''))}
        </li>,
      );
      continue;
    }
    flushBullets();
    nodes.push(
      <p key={`p-${keyIdx++}`} style={{ margin: 0, fontSize: '12.5px', lineHeight: 1.45 }}>
        {renderInlineMarkdown(trimmed)}
      </p>,
    );
  }
  flushBullets();
  return <div class="ty-stack" style={{ gap: '6px' }}>{nodes}</div>;
}

export function openReleaseNotesModal(opts: {
  title: string;
  tag: string;
  body: string;
  releaseUrl?: string;
}): string {
  let modalId = '';
  const bodyText = opts.body.trim();
  modalId = openModal({
    title: `${opts.title} ${opts.tag}`,
    size: 'lg',
    content: (
      <div class="ty-stack" data-release-notes-modal>
        <div
          style={{
            maxHeight: '360px',
            overflow: 'auto',
            padding: '10px 12px',
            borderRadius: 'var(--r-btn)',
            border: '1px solid var(--border)',
            background: 'var(--bg)',
          }}
        >
          {bodyText
            ? renderReleaseMarkdown(bodyText)
            : <span class="ty-muted" style={{ fontSize: '12.5px' }}>{tr('Описание релиза отсутствует.', 'No release notes provided.')}</span>}
        </div>
        <ModalActions>
          {opts.releaseUrl && isSafeUrl(opts.releaseUrl) && (
            <a
              href={opts.releaseUrl}
              target="_blank"
              rel="noopener noreferrer"
              class="btn"
              style={{ marginRight: 'auto' }}
            >
              {tr('Открыть на GitHub', 'Open on GitHub')}
            </a>
          )}
          <button type="button" class="btn btn-primary" onClick={() => closeModal(modalId)}>
            {tr('Закрыть', 'Close')}
          </button>
        </ModalActions>
      </div>
    ),
  });
  return modalId;
}

interface ReleaseEntry {
  tag?: string;
  version?: string;
  name?: string;
  published_at?: string;
  prerelease?: boolean;
  release_url?: string;
  body?: string;
}

function VersionPickerBody({
  component,
  title,
  currentVersion,
  onInstall,
  onClose,
}: {
  component: string;
  title: string;
  currentVersion: string;
  onInstall: (tag: string, releaseUrl?: string) => void;
  onClose: () => void;
}) {
  const [page, setPage] = useState(1);
  const [releases, setReleases] = useState<ReleaseEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  const load = useCallback(async (targetPage: number) => {
    setLoading(true);
    setError('');
    try {
      const resp = await endpoints.components.releases({
        component,
        count: 10,
        page: targetPage,
      });
      setReleases(Array.isArray(resp) ? (resp as ReleaseEntry[]) : []);
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Не удалось загрузить релизы', 'Failed to load releases'));
      setReleases([]);
    } finally {
      setLoading(false);
    }
  }, [component]);

  useEffect(() => {
    void load(page);
  }, [load, page]);

  return (
    <div class="ty-stack" data-version-picker-modal>
      {error && (
        <div class="tachyon-auth-error" role="alert">
          {error}
        </div>
      )}
      {loading ? (
        <div class="ty-muted" style={{ fontSize: '12.5px' }}>
          {tr('Загрузка списка версий…', 'Loading releases…')}
        </div>
      ) : releases.length === 0 ? (
        <div class="ty-muted" style={{ fontSize: '12.5px' }}>
          {tr('Релизы не найдены.', 'No releases found.')}
        </div>
      ) : (
        <div class="ty-stack" style={{ gap: '8px', maxHeight: '340px', overflow: 'auto' }}>
          {releases.map((rel, idx) => {
            const tag = String(rel.tag ?? rel.version ?? '').trim();
            const ver = String(rel.version ?? tag.replace(/^v/i, '')).trim();
            const isCurrent = Boolean(
              currentVersion &&
                (currentVersion === ver || currentVersion === tag || `v${currentVersion}` === tag),
            );
            return (
              <div key={tag || idx} class="ty-snapshot-row" data-release-tag={tag}>
                <div class="ty-stack" style={{ gap: '2px', minWidth: 0 }}>
                  <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                    <strong class="mono" style={{ fontSize: '13px' }}>{tag || ver}</strong>
                    {rel.prerelease && (
                      <span class="tachyon-prerelease-pill">
                        {tag.toLowerCase().includes('rc') ? 'RC' : 'Beta'}
                      </span>
                    )}
                    {isCurrent && (
                      <span class="tachyon-stream-tag">{tr('Установлена', 'Installed')}</span>
                    )}
                  </div>
                  {rel.published_at && (
                    <span class="ty-muted" style={{ fontSize: '11px' }}>
                      {String(rel.published_at).slice(0, 10)}
                    </span>
                  )}
                </div>
                <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                  {rel.body && (
                    <button
                      type="button"
                      class="btn btn-sm"
                      onClick={() =>
                        openReleaseNotesModal({
                          title,
                          tag: tag || ver,
                          body: String(rel.body ?? ''),
                          releaseUrl: rel.release_url,
                        })
                      }
                    >
                      {tr('Описание', 'Notes')}
                    </button>
                  )}
                  <button
                    type="button"
                    class={`btn btn-sm ${isCurrent ? '' : 'btn-primary'}`}
                    disabled={!tag}
                    onClick={() => {
                      onClose();
                      onInstall(tag, rel.release_url);
                    }}
                  >
                    {isCurrent ? tr('Переустановить', 'Reinstall') : tr('Установить', 'Install')}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      )}

      <ModalActions>
        <div class="ty-row" style={{ gap: '6px', marginRight: 'auto' }}>
          <button
            type="button"
            class="btn btn-sm"
            disabled={loading || page <= 1}
            onClick={() => setPage((p) => Math.max(1, p - 1))}
          >
            {tr('Назад', 'Prev')}
          </button>
          <span class="ty-muted ty-tabnum" style={{ fontSize: '12px' }}>
            {page}
          </span>
          <button
            type="button"
            class="btn btn-sm"
            disabled={loading || releases.length < 10}
            onClick={() => setPage((p) => p + 1)}
          >
            {tr('Далее', 'Next')}
          </button>
        </div>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openVersionPickerModal(opts: {
  component: string;
  title: string;
  currentVersion: string;
  onInstall: (tag: string, releaseUrl?: string) => void;
}): string {
  let modalId = '';
  modalId = openModal({
    title: tr(`Выбор версии: ${opts.title}`, `Select version: ${opts.title}`),
    size: 'lg',
    content: (
      <VersionPickerBody
        component={opts.component}
        title={opts.title}
        currentVersion={opts.currentVersion}
        onInstall={opts.onInstall}
        onClose={() => {
          if (modalId) closeModal(modalId);
        }}
      />
    ),
  });
  return modalId;
}

function EditionSwitchBody({
  currentEdition,
  targetEdition,
  preflight,
  onConfirm,
  onClose,
}: {
  currentEdition: 'full' | 'light';
  targetEdition: 'full' | 'light';
  preflight: Record<string, unknown>;
  onConfirm: (withCore: boolean) => void;
  onClose: () => void;
}) {
  const [withCore, setWithCore] = useState(true);
  const warnings = Array.isArray(preflight.warnings)
    ? (preflight.warnings as unknown[]).map((w) => String(w))
    : [];
  const targetLabel = targetEdition === 'light' ? 'Light' : 'Full';
  const curLabel = currentEdition === 'light' ? 'Light' : 'Full';

  return (
    <div class="ty-stack" data-edition-switch-modal>
      <p style={{ margin: 0, fontSize: '13px', lineHeight: 1.5 }}>
        {withCore
          ? tr(
              `Переключить панель (${curLabel} → ${targetLabel}) и ядро tachyon-core на редакцию ${targetLabel}?`,
              `Switch panel (${curLabel} → ${targetLabel}) and tachyon-core to ${targetLabel}?`,
            )
          : tr(
              `Переключить панель (${curLabel} → ${targetLabel}) без изменения редакции ядра tachyon-core?`,
              `Switch panel (${curLabel} → ${targetLabel}) while keeping the current tachyon-core edition?`,
            )}
      </p>
      <p class="ty-muted" style={{ margin: 0, fontSize: '12px' }}>
        {tr(
          'Конфигурация сохраняется без потерь. Обратный переход доступен в любой момент.',
          'All configuration is preserved without data loss. You can switch back anytime.',
        )}
      </p>
      <label class="ty-row" style={{ gap: '8px', fontSize: '12.5px' }}>
        <input
          type="checkbox"
          checked={withCore}
          onChange={(e) => setWithCore((e.currentTarget as HTMLInputElement).checked)}
        />
        {tr('Также переключить tachyon-core', 'Also switch tachyon-core')}
      </label>
      {warnings.length > 0 && (
        <div class="tachyon-ipv6-warning-banner" role="status">
          <ul style={{ margin: 0, paddingLeft: '16px' }}>
            {warnings.map((w, i) => (
              <li key={i}>{w}</li>
            ))}
          </ul>
        </div>
      )}
      <ModalActions>
        <button type="button" class="btn" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-primary"
          data-confirm-edition-switch
          onClick={() => {
            onClose();
            onConfirm(withCore);
          }}
        >
          {targetEdition === 'light'
            ? tr('Переключить на Light', 'Switch to Light')
            : tr('Переключить на Full', 'Switch to Full')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openEditionSwitchModal(opts: {
  currentEdition: 'full' | 'light';
  targetEdition: 'full' | 'light';
  preflight: Record<string, unknown>;
  onConfirm: (withCore: boolean) => void;
}): string {
  let modalId = '';
  modalId = openModal({
    title: tr('Переключение редакции сборки', 'Switch Build Edition'),
    size: 'md',
    content: (
      <EditionSwitchBody
        currentEdition={opts.currentEdition}
        targetEdition={opts.targetEdition}
        preflight={opts.preflight}
        onConfirm={opts.onConfirm}
        onClose={() => {
          if (modalId) closeModal(modalId);
        }}
      />
    ),
  });
  return modalId;
}

export async function copyToClipboard(text: string, okMsgRu: string, okMsgEn: string): Promise<void> {
  try {
    await navigator.clipboard?.writeText(text);
    showToast(tr(okMsgRu, okMsgEn), 'success');
  } catch {
    showToast(tr('Не удалось скопировать в буфер обмена', 'Failed to copy to clipboard'), 'error');
  }
}
