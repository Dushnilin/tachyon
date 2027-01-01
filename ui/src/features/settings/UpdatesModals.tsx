import type { ComponentChildren } from 'preact';
import { useCallback, useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { ModalActions } from '../../components/Modal';
import { Switch } from '../../components/Switch';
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
  let inCodeBlock = false;
  let codeLines: string[] = [];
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

  const flushCodeBlock = () => {
    if (codeLines.length > 0) {
      nodes.push(
        <pre
          key={`pre-${keyIdx++}`}
          class="mono"
          style={{
            margin: '4px 0',
            padding: '8px 10px',
            borderRadius: '6px',
            background: 'var(--hover)',
            overflowX: 'auto',
            fontSize: '12px',
            whiteSpace: 'pre-wrap',
            wordBreak: 'break-word',
          }}
        >
          {codeLines.join('\n')}
        </pre>,
      );
      codeLines = [];
    }
  };

  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    if (trimmed.startsWith('```')) {
      flushBullets();
      if (inCodeBlock) {
        flushCodeBlock();
        inCodeBlock = false;
      } else {
        inCodeBlock = true;
      }
      continue;
    }
    if (inCodeBlock) {
      codeLines.push(rawLine);
      continue;
    }
    if (!trimmed) {
      flushBullets();
      continue;
    }
    if (/^(-{3,}|\*{3,})$/.test(trimmed)) {
      flushBullets();
      nodes.push(
        <hr
          key={`hr-${keyIdx++}`}
          style={{ border: 'none', borderTop: '1px solid var(--border)', margin: '6px 0' }}
        />,
      );
      continue;
    }
    if (/^#{1,4}\s+/.test(trimmed)) {
      flushBullets();
      const text = trimmed.replace(/^#{1,4}\s+/, '');
      nodes.push(
        <div key={`h-${keyIdx++}`} style={{ fontWeight: 600, fontSize: '13.5px', marginTop: '6px' }}>
          {renderInlineMarkdown(text)}
        </div>,
      );
      continue;
    }
    const bulletMatch = /^(?:[-*•]|\d+\.)\s+(.+)$/.exec(trimmed);
    if (bulletMatch) {
      bullets.push(
        <li key={`li-${keyIdx++}`} style={{ fontSize: '12.5px', lineHeight: 1.45 }}>
          {renderInlineMarkdown(bulletMatch[1])}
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
  flushCodeBlock();
  return <div class="ty-stack" style={{ gap: '6px' }}>{nodes}</div>;
}

export interface CompareCommit {
  sha: string;
  message: string;
  date?: string;
  url?: string;
}

function shortHexSha(raw?: string): string {
  const c = (raw ?? '').trim();
  return /^[0-9a-f]{7,40}$/i.test(c) ? c.slice(0, 7).toLowerCase() : '';
}

export function normalizeCompareCommits(raw: unknown): CompareCommit[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((item) => {
    if (!item || typeof item !== 'object') return [];
    const o = item as Record<string, unknown>;
    const sha = String(o.sha ?? '').trim().slice(0, 7);
    const message = String(o.message ?? '').trim();
    if (!sha && !message) return [];
    const date = String(o.date ?? '').trim();
    const url = String(o.url ?? '').trim();
    return [{ sha, message, ...(date ? { date } : {}), ...(url && isSafeUrl(url) ? { url } : {}) }];
  });
}

export function buildCompareUrl(
  repoOrUrl: string,
  currentSha?: string,
  latestSha?: string,
  explicitUrl?: string,
): string {
  const exp = (explicitUrl ?? '').trim();
  if (exp && isSafeUrl(exp)) return exp;
  const m = repoOrUrl.trim().match(/^(?:https?:\/\/github\.com\/)?([^/\s.]+\/[^/\s.]+)/i);
  const cur = shortHexSha(currentSha);
  const lat = shortHexSha(latestSha);
  if (!m || !cur || !lat || cur === lat) return '';
  return `https://github.com/${m[1].replace(/\.git$/i, '')}/compare/${cur}...${lat}`;
}

function normalizeReleaseTag(tag: string): string {
  return tag.trim().replace(/^v/i, '').toLowerCase();
}

function ReleaseNotesBody({
  component,
  title,
  tag,
  initialBody,
  releaseUrl,
  repo,
  currentSha,
  latestSha,
  compareUrl,
  compareCommits,
  compareTotalCommits,
  onClose,
}: {
  component?: string;
  title: string;
  tag: string;
  initialBody: string;
  releaseUrl?: string;
  repo?: string;
  currentSha?: string;
  latestSha?: string;
  compareUrl?: string;
  compareCommits?: CompareCommit[];
  compareTotalCommits?: number;
  onClose: () => void;
}) {
  const initialTrimmed = initialBody.trim();
  const needsFetch = !initialTrimmed || initialTrimmed.endsWith('\n...');
  const comp = component || (title.toLowerCase().includes('core') ? 'tachyon-core' : 'tachyon');
  const shortCur = shortHexSha(currentSha);
  const shortLatest = shortHexSha(latestSha);
  const hasSameReleaseDiff = Boolean(shortCur && shortLatest && shortCur !== shortLatest);
  const initialCommits = normalizeCompareCommits(compareCommits);

  const [notes, setNotes] = useState(initialTrimmed);
  const [loading, setLoading] = useState(needsFetch);
  const [commits, setCommits] = useState<CompareCommit[]>(initialCommits);
  const [totalCommits, setTotalCommits] = useState<number>(
    compareTotalCommits && compareTotalCommits > 0 ? compareTotalCommits : initialCommits.length,
  );
  const [activeCompareUrl, setActiveCompareUrl] = useState<string>(() =>
    buildCompareUrl(repo || releaseUrl || '', currentSha, latestSha, compareUrl),
  );
  const [compareLoading, setCompareLoading] = useState<boolean>(
    hasSameReleaseDiff && initialCommits.length === 0,
  );

  useEffect(() => {
    if (!needsFetch) return;
    let active = true;
    const reqNorm = normalizeReleaseTag(tag);
    const loadFullNotes = async () => {
      try {
        let matchedBody = '';
        for (let page = 1; page <= 5; page++) {
          const resp = await endpoints.components.releases({ component: comp, count: 5, page });
          const list = Array.isArray(resp) ? (resp as ReleaseEntry[]) : [];
          if (list.length === 0) break;
          const exact = reqNorm
            ? list.find((r) => normalizeReleaseTag(String(r.tag ?? r.version ?? '')) === reqNorm)
            : list[0];
          if (exact?.body) {
            matchedBody = String(exact.body).trim();
            break;
          }
          if (list.length < 5) break;
        }
        if (active && matchedBody) {
          setNotes(matchedBody);
        }
      } catch {
        // Keep fallback initialBody if fetch fails
      } finally {
        if (active) setLoading(false);
      }
    };
    void loadFullNotes();
    return () => {
      active = false;
    };
  }, [comp, tag, needsFetch]);

  useEffect(() => {
    if (!hasSameReleaseDiff || initialCommits.length > 0 || !currentSha || !latestSha) return;
    let active = true;
    const loadCompare = async () => {
      try {
        const resp = await endpoints.components.compare({
          component: comp,
          base: currentSha,
          head: latestSha,
        });
        if (!active) return;
        const nextCommits = normalizeCompareCommits(resp?.commits);
        const nextTotal = Number(resp?.total_commits ?? nextCommits.length) || nextCommits.length;
        const nextUrl = String(resp?.compare_url ?? '').trim();
        if (nextCommits.length > 0) {
          setCommits(nextCommits);
          setTotalCommits(nextTotal);
        }
        if (nextUrl && isSafeUrl(nextUrl)) {
          setActiveCompareUrl(nextUrl);
        }
      } catch {
        // Keep fallback GitHub link if commit list fetch fails.
      } finally {
        if (active) setCompareLoading(false);
      }
    };
    void loadCompare();
    return () => {
      active = false;
    };
  }, [comp, currentSha, latestSha, hasSameReleaseDiff, initialCommits.length]);

  return (
    <div class="ty-stack" data-release-notes-modal>
      {hasSameReleaseDiff && (
        <div class="ty-cmp-box" data-same-release-changes>
          <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
            <strong style={{ fontSize: '12px' }}>{tr('Изменения в сборке', 'Build changes')}</strong>
            {activeCompareUrl && isSafeUrl(activeCompareUrl) ? (
              <a
                href={activeCompareUrl}
                target="_blank"
                rel="noopener noreferrer"
                class="tachyon_updates-row__status-link mono ty-tabnum"
                data-release-notes-compare-link
              >
                {shortCur} → {shortLatest}
              </a>
            ) : (
              <span class="mono ty-tabnum ty-muted" style={{ fontSize: '12px' }}>
                {shortCur} → {shortLatest}
              </span>
            )}
          </div>
          {compareLoading ? (
            <span class="ty-muted" style={{ fontSize: '12px' }}>…</span>
          ) : commits.length > 0 ? (
            <>
              <ul class="ty-cmp-list">
                {commits.map((c, idx) => (
                  <li key={`${c.sha}-${idx}`} class="ty-cmp-item">
                    {c.url && isSafeUrl(c.url) ? (
                      <a href={c.url} target="_blank" rel="noopener noreferrer" class="ty-cmp-sha mono ty-tabnum">
                        {c.sha}
                      </a>
                    ) : (
                      <span class="ty-cmp-sha mono ty-tabnum">{c.sha}</span>
                    )}
                    <span style={{ flex: 1, minWidth: 0, wordBreak: 'break-word' }}>{c.message}</span>
                    {c.date && c.date.length >= 10 && (
                      <span class="ty-muted ty-tabnum" style={{ flexShrink: 0, fontSize: '11px' }}>
                        {`${c.date.slice(8, 10)}.${c.date.slice(5, 7)}`}
                      </span>
                    )}
                  </li>
                ))}
              </ul>
              {totalCommits > commits.length && (
                <div class="ty-muted" style={{ fontSize: '11.5px' }}>{`${commits.length} / ${totalCommits}`}</div>
              )}
            </>
          ) : (
            <span class="ty-muted" style={{ fontSize: '12px' }}>
              {tr('Список коммитов недоступен.', 'Commit list unavailable.')}
            </span>
          )}
        </div>
      )}
      <div class="ty-row" style={{ justifyContent: 'space-between', alignItems: 'center', gap: '8px' }}>
        <span class="ty-muted" style={{ fontSize: '12px' }}>
          {tr('Что нового', "What's new")}
        </span>
        <button
          type="button"
          class="btn btn-sm"
          data-release-notes-copy
          disabled={!notes}
          onClick={() => void copyToClipboard(notes, 'Описание скопировано', 'Release notes copied')}
        >
          {tr('Копировать', 'Copy')}
        </button>
      </div>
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
        {loading && !notes ? (
          <span class="ty-muted" style={{ fontSize: '12.5px' }}>
            {tr('Загрузка описания релиза…', 'Loading release notes…')}
          </span>
        ) : notes ? (
          renderReleaseMarkdown(notes)
        ) : (
          <span class="ty-muted" style={{ fontSize: '12.5px' }}>
            {tr('Описание релиза отсутствует.', 'No release notes provided.')}
          </span>
        )}
      </div>
      <ModalActions>
        {activeCompareUrl && isSafeUrl(activeCompareUrl) && (
          <a
            href={activeCompareUrl}
            target="_blank"
            rel="noopener noreferrer"
            class="btn"
            data-release-notes-compare-btn
            style={{ marginRight: releaseUrl && isSafeUrl(releaseUrl) ? undefined : 'auto' }}
          >
            {tr('Сравнить на GitHub', 'Compare on GitHub')}
          </a>
        )}
        {releaseUrl && isSafeUrl(releaseUrl) && (
          <a
            href={releaseUrl}
            target="_blank"
            rel="noopener noreferrer"
            class="btn"
            style={{ marginRight: 'auto' }}
          >
            {tr('Открыть на GitHub', 'Open on GitHub')}
          </a>
        )}
        <button type="button" class="btn btn-primary" onClick={onClose}>
          {tr('Закрыть', 'Close')}
        </button>
      </ModalActions>
    </div>
  );
}

export function openReleaseNotesModal(opts: {
  component?: string;
  title: string;
  tag: string;
  body: string;
  releaseUrl?: string;
  repo?: string;
  currentSha?: string;
  latestSha?: string;
  compareUrl?: string;
  compareCommits?: CompareCommit[];
  compareTotalCommits?: number;
}): string {
  let modalId = '';
  modalId = openModal({
    title: `${opts.title} ${opts.tag}`,
    size: 'lg',
    content: (
      <ReleaseNotesBody
        component={opts.component}
        title={opts.title}
        tag={opts.tag}
        initialBody={opts.body}
        releaseUrl={opts.releaseUrl}
        repo={opts.repo}
        currentSha={opts.currentSha}
        latestSha={opts.latestSha}
        compareUrl={opts.compareUrl}
        compareCommits={opts.compareCommits}
        compareTotalCommits={opts.compareTotalCommits}
        onClose={() => closeModal(modalId)}
      />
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
  channel: initialChannel = 'auto',
  onChannelChange,
  onInstall,
  onClose,
}: {
  component: string;
  title: string;
  currentVersion: string;
  channel?: string;
  onChannelChange?: (nextChannel: string) => void;
  onInstall: (tag: string, releaseUrl?: string) => void;
  onClose: () => void;
}) {
  const [page, setPage] = useState(1);
  const [channel, setChannel] = useState(initialChannel || 'auto');
  const [channelBusy, setChannelBusy] = useState(false);
  const [customTag, setCustomTag] = useState('');
  const [releases, setReleases] = useState<ReleaseEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState('');

  const load = useCallback(async (targetPage: number) => {
    setLoading(true);
    setError('');
    try {
      const resp = await endpoints.components.releases({
        component,
        count: 5,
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

  const handleChannelSelect = async (nextChannel: string) => {
    if (channelBusy || nextChannel === channel) return;
    setChannelBusy(true);
    const prev = channel;
    setChannel(nextChannel);
    try {
      await endpoints.components.action({
        component: 'tachyon',
        action: 'set_update_channel',
        variant: nextChannel,
      });
      onChannelChange?.(nextChannel);
      setPage(1);
      await load(1);
    } catch (err) {
      setChannel(prev);
      setError(err instanceof Error ? err.message : tr('Не удалось сменить канал обновлений', 'Failed to switch update channel'));
    } finally {
      setChannelBusy(false);
    }
  };

  const handleInstallCustomTag = () => {
    const trimmed = customTag.trim();
    if (!trimmed) return;
    onClose();
    onInstall(trimmed);
  };

  return (
    <div class="ty-stack" data-version-picker-modal>
      <div class="ty-row" style={{ gap: '8px', flexWrap: 'wrap', alignItems: 'center' }}>
        <label class="ty-row" style={{ gap: '6px', fontSize: '12px' }}>
          <span class="ty-muted">{tr('Канал:', 'Channel:')}</span>
          <select
            class="ty-select tachyon-version-picker__channel-select"
            data-version-picker-channel
            aria-label={tr('Канал обновлений', 'Update channel')}
            style={{ width: 'auto', minHeight: '30px', fontSize: '12px', padding: '2px 26px 2px 8px' }}
            value={channel}
            disabled={channelBusy || loading}
            onChange={(e) => void handleChannelSelect((e.currentTarget as HTMLSelectElement).value)}
          >
            <option value="auto">{tr('Авто (по текущей сборке)', 'Auto (follow current build)')}</option>
            <option value="stable">{tr('Только стабильные', 'Stable only')}</option>
            <option value="beta">{tr('Beta и RC (предрелизные)', 'Beta & RC (prereleases)')}</option>
          </select>
        </label>
        <div class="ty-row" style={{ gap: '6px', flex: '1 1 220px', minWidth: '180px' }}>
          <input
            type="text"
            class="ty-input mono"
            data-version-picker-custom-tag
            style={{ flex: '1 1 auto', minHeight: '30px', fontSize: '12px' }}
            placeholder={tr('Пользовательский тег (например v1.2.3)', 'Custom tag (e.g. v1.2.3)')}
            value={customTag}
            onInput={(e) => setCustomTag((e.currentTarget as HTMLInputElement).value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && customTag.trim()) {
                e.preventDefault();
                handleInstallCustomTag();
              }
            }}
          />
          <button
            type="button"
            class="btn btn-sm btn-primary"
            data-version-picker-custom-install
            disabled={!customTag.trim() || channelBusy}
            onClick={handleInstallCustomTag}
          >
            {tr('Установить', 'Install')}
          </button>
        </div>
      </div>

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
        <div class="tachyon-version-picker__list">
          {releases.map((rel, idx) => {
            const tag = String(rel.tag ?? rel.version ?? '').trim();
            const ver = String(rel.version ?? tag.replace(/^v/i, '')).trim();
            const isCurrent = Boolean(
              currentVersion &&
                (currentVersion === ver || currentVersion === tag || `v${currentVersion}` === tag),
            );
            return (
              <div key={tag || idx} class="tachyon-version-picker__item" data-release-tag={tag}>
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
                      title={tr('Описание релиза', 'Release notes')}
                      aria-label={tr('Описание релиза', 'Release notes')}
                      onClick={() =>
                        openReleaseNotesModal({
                          component,
                          title,
                          tag: tag || ver,
                          body: String(rel.body ?? ''),
                          releaseUrl: rel.release_url,
                        })
                      }
                    >
                      <svg
                        width="13"
                        height="13"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                        aria-hidden="true"
                      >
                        <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
                        <polyline points="14 2 14 8 20 8" />
                        <line x1="16" y1="13" x2="8" y2="13" />
                        <line x1="16" y1="17" x2="8" y2="17" />
                      </svg>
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
            {tr('← Предыдущая', '← Prev')}
          </button>
          <span class="ty-muted ty-tabnum" style={{ fontSize: '12px' }}>
            {tr(`Страница ${page}`, `Page ${page}`)}
          </span>
          <button
            type="button"
            class="btn btn-sm"
            disabled={loading || releases.length < 5}
            onClick={() => setPage((p) => p + 1)}
          >
            {tr('Следующая →', 'Next →')}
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
  channel?: string;
  onChannelChange?: (nextChannel: string) => void;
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
        channel={opts.channel}
        onChannelChange={opts.onChannelChange}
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
        <Switch checked={withCore} onChange={setWithCore} />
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
