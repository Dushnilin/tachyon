import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import { tr } from '../../i18n';
import { showToast } from '../../store/toastStore';

interface RebuildPreview {
  old_id: string;
  new_id: string;
  preserved: Array<{ field: string; count: number }>;
  new_defaults: Array<{ field: string; value: string; reason?: string }>;
  auto_migrated: Array<{ field: string; from: string; to: string }>;
  conflicts: Array<{ field: string; value: string; action: string; reason?: string }>;
  references: Array<{ kind: string; id: string; label: string; field: string }>;
  old_yaml: string;
  new_yaml: string;
  validation: { ok: boolean; errors: string[] };
}

interface Props {
  sectionId: string;
  sectionLabel: string;
  onClose: () => void;
  onApplied: () => void;
}

export function SectionRebuildModal({ sectionId, sectionLabel, onClose, onApplied }: Props) {
  const [disableOld, setDisableOld] = useState(true);
  const [rewireRefs, setRewireRefs] = useState(true);
  const [applyMigrations, setApplyMigrations] = useState(true);
  const [stripBroken, setStripBroken] = useState(true);
  const [preview, setPreview] = useState<RebuildPreview | null>(null);
  const [loading, setLoading] = useState(true);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState('');

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError('');
    endpoints.sections
      .rebuildPreview({
        id: sectionId,
        apply_auto_migrations: applyMigrations,
        strip_broken_refs: stripBroken,
      })
      .then((res) => {
        if (!active) return;
        setPreview(res as unknown as RebuildPreview);
      })
      .catch((err) => {
        if (!active) return;
        setError(err instanceof Error ? err.message : tr('Ошибка предпросмотра', 'Preview failed'));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [sectionId, applyMigrations, stripBroken]);

  const apply = async () => {
    setApplying(true);
    setError('');
    try {
      await endpoints.sections.rebuildApply({
        id: sectionId,
        disable_old: disableOld,
        rewire_refs: rewireRefs,
        apply_auto_migrations: applyMigrations,
        strip_broken_refs: stripBroken,
      });
      showToast(tr('Секция пересоздана', 'Section rebuilt'), 'success');
      onApplied();
      onClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : tr('Ошибка пересоздания', 'Rebuild failed'));
    } finally {
      setApplying(false);
    }
  };

  const valid = Boolean(preview?.validation?.ok);
  const box = { border: '1px solid var(--border)', borderRadius: '6px', padding: '8px 10px' };
  const s11 = { fontSize: '11.5px' };
  const hdr = { fontWeight: 600, fontSize: '12px', marginBottom: '4px' };
  const ul = { margin: 0, paddingLeft: '16px', ...s11 };

  return (
    <div class="ty-stack" style={{ gap: '10px' }} data-section-rebuild-modal>
      <div class="ty-muted" style={{ fontSize: '12px' }}>
        {sectionLabel} ({sectionId}){preview ? ` -> ${preview.new_id}` : ''}
      </div>

      {error && (
        <div role="alert" style={{ ...box, borderColor: 'var(--danger, #e55)', fontSize: '12px' }}>
          {error}
        </div>
      )}

      {loading && !preview && (
        <div class="ty-muted">{tr('Загрузка предпросмотра...', 'Loading preview...')}</div>
      )}

      {preview && (
        <>
          <div style={{ ...box, fontSize: '12px', borderColor: valid ? 'var(--ok, #2ea043)' : 'var(--danger, #e55)' }}>
            {valid
              ? tr('Проверка dry-run: OK', 'Dry-run check: OK')
              : `${tr('Ошибки проверки:', 'Validation errors:')} ${preview.validation.errors.join('; ')}`}
          </div>

          <div style={box}>
            <div style={hdr}>
              {tr('Переносится без изменений', 'Preserved unchanged')}
            </div>
            {preview.preserved.length === 0 ? (
              <div class="ty-muted" style={s11}>-</div>
            ) : (
              <div class="ty-row ty-fw" style={{ gap: '6px', ...s11 }}>
                {preview.preserved.map((p) => (
                  <span key={p.field} class="tachyon-studio-chip tachyon-studio-chip--muted">
                    {p.field}: {p.count}
                  </span>
                ))}
              </div>
            )}
          </div>

          <div style={box}>
            <div style={hdr}>
              {tr('Новые настройки версии', 'New version defaults')}
            </div>
            {preview.new_defaults.length === 0 ? (
              <div class="ty-muted" style={s11}>-</div>
            ) : (
              <ul style={ul}>
                {preview.new_defaults.map((d) => (
                  <li key={d.field}><code>{d.field}</code>: <code>{d.value}</code></li>
                ))}
              </ul>
            )}
          </div>

          <div style={box}>
            <div class="ty-row" style={{ justifyContent: 'space-between', marginBottom: '4px' }}>
              <span style={{ fontWeight: 600, fontSize: '12px' }}>
                {tr('Автоматические переносы', 'Automatic migrations')}
              </span>
              <label class="ty-row" style={{ gap: '4px', ...s11 }}>
                <input
                  type="checkbox"
                  checked={applyMigrations}
                  onChange={(e) => setApplyMigrations((e.currentTarget as HTMLInputElement).checked)}
                />
                {tr('Применить автопереносы', 'Apply migrations')}
              </label>
            </div>
            {preview.auto_migrated.length === 0 ? (
              <div class="ty-muted" style={s11}>-</div>
            ) : (
              <ul style={ul}>
                {preview.auto_migrated.map((m, i) => (
                  <li key={i}><code>{m.field}</code>: {m.from} {'->'} {m.to}</li>
                ))}
              </ul>
            )}
          </div>

          <div style={box}>
            <div class="ty-row" style={{ justifyContent: 'space-between', marginBottom: '4px' }}>
              <span style={{ fontWeight: 600, fontSize: '12px' }}>
                {tr('Конфликты и устаревшие поля', 'Conflicts & legacy fields')}
              </span>
              <label class="ty-row" style={{ gap: '4px', ...s11 }}>
                <input
                  type="checkbox"
                  checked={stripBroken}
                  onChange={(e) => setStripBroken((e.currentTarget as HTMLInputElement).checked)}
                />
                {tr('Очистить битые ссылки', 'Strip broken refs')}
              </label>
            </div>
            {preview.conflicts.length === 0 ? (
              <div class="ty-muted" style={s11}>-</div>
            ) : (
              <ul style={ul}>
                {preview.conflicts.map((c, i) => (
                  <li key={i}><code>{c.field}</code>: <code>{c.value}</code> ({c.action})</li>
                ))}
              </ul>
            )}
          </div>

          <details style={box}>
            <summary style={{ cursor: 'pointer', fontSize: '12px', fontWeight: 600 }}>
              {tr('YAML Diff (Старая -> Новая)', 'YAML Diff (Old -> New)')}
            </summary>
            <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: '8px', marginTop: '8px' }}>
              <pre class="mono" style={{ margin: 0, fontSize: '11px', overflow: 'auto', maxHeight: '220px' }}>{preview.old_yaml}</pre>
              <pre class="mono" style={{ margin: 0, fontSize: '11px', overflow: 'auto', maxHeight: '220px' }}>{preview.new_yaml}</pre>
            </div>
          </details>

          <div class="ty-stack" style={{ gap: '6px', fontSize: '12px' }}>
            <label class="ty-row" style={{ gap: '6px' }}>
              <input
                type="checkbox"
                checked={disableOld}
                onChange={(e) => setDisableOld((e.currentTarget as HTMLInputElement).checked)}
              />
              {tr('Отключить старую секцию ([old])', 'Disable old section ([old])')}
            </label>
            <label class="ty-row" style={{ gap: '6px' }}>
              <input
                type="checkbox"
                checked={rewireRefs}
                onChange={(e) => setRewireRefs((e.currentTarget as HTMLInputElement).checked)}
              />
              {tr('Переключить ссылки из групп и сценариев', 'Rewire references from groups and scenarios')} ({preview.references.length})
            </label>
            {preview.references.length > 0 && (
              <div class="ty-muted" style={{ fontSize: '11px', paddingLeft: '20px' }}>
                {preview.references.map((r) => `${r.label}.${r.field}`).join(', ')}
              </div>
            )}
          </div>
        </>
      )}

      <div class="ty-row" style={{ justifyContent: 'flex-end', gap: '8px' }}>
        <button type="button" class="btn btn-sm" onClick={onClose}>
          {tr('Отмена', 'Cancel')}
        </button>
        <button
          type="button"
          class="btn btn-sm btn-primary"
          disabled={loading || applying || !valid}
          onClick={() => void apply()}
        >
          {applying ? tr('Применение...', 'Applying...') : tr('Создать новую секцию', 'Create rebuilt section')}
        </button>
      </div>
    </div>
  );
}
