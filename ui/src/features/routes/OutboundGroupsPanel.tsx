import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { confirmDialog } from '../../components/ConfirmDialog';
import { IconEdit, IconPlus, IconTrash } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asString } from '../dashboard/helpers';
import { entityId, entityLabel, isEnabled, makeId, parseStringList } from './types';

function GroupEditorModal({
  modalId,
  initial,
  sources,
  onSaved,
}: {
  modalId: string;
  initial: JsonRecord | null;
  sources: JsonRecord[];
  onSaved: () => void;
}) {
  const isNew = !initial;
  const [name, setName] = useState(asString(initial?.name));
  const [enabled, setEnabled] = useState(initial ? isEnabled(initial) : true);
  const [failPolicy, setFailPolicy] = useState(asString(initial?.fail_policy, 'last_alive'));
  const [filterMode, setFilterMode] = useState(asString(initial?.filter_mode, 'include'));
  const [sourceRefs, setSourceRefs] = useState<string[]>(() => parseStringList(initial?.source_refs));
  const [primaryRefs, setPrimaryRefs] = useState<string[]>(() => parseStringList(initial?.primary_refs));
  const [backupRefs, setBackupRefs] = useState<string[]>(() => parseStringList(initial?.backup_refs));
  const [incFlags, setIncFlags] = useState(() => parseStringList(initial?.include_country_flags).join(', '));
  const [excFlags, setExcFlags] = useState(() => parseStringList(initial?.exclude_country_flags).join(', '));
  const [incProtos, setIncProtos] = useState(() => parseStringList(initial?.include_protocols).join(', '));
  const [incPrefixes, setIncPrefixes] = useState(() => parseStringList(initial?.include_prefixes).join(', '));
  const [incRegex, setIncRegex] = useState(() => asString(initial?.include_name_regex));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const srcChoices = sources.map((s) => ({
    value: entityId(s),
    label: entityLabel(s),
    badge: asString(s.source_type),
  }));

  const handleSave = async () => {
    const cleanName = name.trim();
    if (!cleanName) {
      setError(tr('Укажите название', 'Name required'));
      return;
    }
    setSaving(true);
    setError('');
    try {
      const resp = await endpoints.groups.save({
        ...(initial ?? {}),
        id: isNew ? makeId('grp') : entityId(initial),
        enabled,
        name: cleanName,
        fail_policy: failPolicy,
        filter_mode: filterMode,
        source_refs: sourceRefs,
        primary_refs: primaryRefs,
        backup_refs: backupRefs,
        include_country_flags: parseStringList(incFlags),
        exclude_country_flags: parseStringList(excFlags),
        include_protocols: parseStringList(incProtos),
        include_prefixes: parseStringList(incPrefixes),
        include_name_regex: incRegex.trim(),
      });
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Ошибка сохранения', 'Save failed')));
        return;
      }
      showToast(tr('Группа сохранена', 'Group saved'), 'success');
      onSaved();
      closeModal(modalId);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  };

  const refPickers: Array<[string, string[], (v: string[]) => void]> = [
    ['source_refs', sourceRefs, setSourceRefs],
    ['primary_refs', primaryRefs, setPrimaryRefs],
    ['backup_refs', backupRefs, setBackupRefs],
  ];
  const textFields: Array<[string, string, (v: string) => void, string]> = [
    [tr('Страны (вкл)', 'Include'), incFlags, setIncFlags, 'NL, DE'],
    [tr('Страны (искл)', 'Exclude'), excFlags, setExcFlags, 'RU, CN'],
    [tr('Протоколы', 'Protocols'), incProtos, setIncProtos, 'vless, hy2'],
    [tr('Префиксы', 'Prefixes'), incPrefixes, setIncPrefixes, 'VIP, EU'],
  ];

  return (
    <div class="ty-stack" data-outbound-group-modal>
      {error && <div role="alert" class="badge badge-danger">{error}</div>}
      <div class="ty-quick-template-grid">
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Название', 'Name')}</span>
          <input
            type="text"
            class="ty-input"
            data-group-name-input
            value={name}
            placeholder="EU Pool"
            onInput={(e) => setName((e.currentTarget as HTMLInputElement).value)}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Политика отказа', 'Fail policy')}</span>
          <Select
            value={failPolicy}
            onChange={setFailPolicy}
            options={[
              { value: 'last_alive', label: 'last_alive' },
              { value: 'direct', label: 'direct' },
              { value: 'block', label: 'block' },
            ]}
          />
        </label>
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Фильтр', 'Filter')}</span>
          <Select
            value={filterMode}
            onChange={setFilterMode}
            options={[{ value: 'include', label: 'include' }, { value: 'exclude', label: 'exclude' }, { value: 'mixed', label: 'mixed' }]}
          />
        </label>
      </div>
      <Switch checked={enabled} label={tr('Активна', 'Enabled')} onChange={setEnabled} />
      <div class="ty-quick-template-grid">
        {refPickers.map(([lbl, vals, set]) => (
          <div key={lbl} class="ty-stack" style={{ gap: '4px' }}>
            <span class="mono" style={{ fontSize: '11.5px' }}>{lbl}</span>
            <SearchableMultiSelect values={vals} choices={srcChoices} showChips onChange={set} />
          </div>
        ))}
      </div>
      <div class="ty-quick-template-grid">
        {textFields.map(([lbl, val, set, ph]) => (
          <label key={lbl} class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{lbl}</span>
            <input type="text" class="ty-input" placeholder={ph} value={val} onInput={(e) => set((e.currentTarget as HTMLInputElement).value)} />
          </label>
        ))}
      </div>
      <input
        type="text"
        class="ty-input mono"
        placeholder="Regex: (DE|NL).*10G"
        value={incRegex}
        onInput={(e) => setIncRegex((e.currentTarget as HTMLInputElement).value)}
      />
      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>{tr('Отмена', 'Cancel')}</button>
        <button type="button" class="btn btn-primary" disabled={saving} data-group-save onClick={() => void handleSave()}>
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}

export function OutboundGroupsPanel({ groups, sources, onChanged }: { groups: JsonRecord[]; sources: JsonRecord[]; onChanged: () => void }) {
  const openEditor = (grp: JsonRecord | null) => {
    openModal({
      id: 'outbound-group-editor',
      title: grp ? entityLabel(grp) : tr('Новая группа (Layer 2)', 'New group'),
      size: 'lg',
      content: <GroupEditorModal modalId="outbound-group-editor" initial={grp} sources={sources} onSaved={onChanged} />,
    });
  };

  const handleDelete = async (grp: JsonRecord) => {
    if (!(await confirmDialog({ title: tr('Удалить группу?', 'Delete?'), message: entityLabel(grp), danger: true }))) return;
    try {
      const resp = await endpoints.groups.delete(entityId(grp));
      if (resp.ok === false) {
        showToast(asString(resp.error, tr('Ошибка удаления', 'Delete failed')), 'error');
        return;
      }
      onChanged();
    } catch (err) {
      showToast(err instanceof Error ? err.message : String(err), 'error');
    }
  };

  return (
    <div class="tachyon-studio-panel" data-outbound-groups-panel>
      <div class="ty-row" style={{ justifyContent: 'space-between', flexWrap: 'wrap', gap: '8px' }}>
        <strong style={{ fontSize: '13.5px' }}>{tr('Группы узлов (Layer 2)', 'Outbound Groups')}</strong>
        <button type="button" class="btn btn-sm btn-primary" data-add-group onClick={() => openEditor(null)}>
          <IconPlus size={13} />
          <span>{tr('Создать группу', 'Create group')}</span>
        </button>
      </div>
      {groups.length === 0 ? (
        <div class="ty-muted" style={{ fontSize: '12.5px' }}>{tr('Группы не настроены.', 'No groups.')}</div>
      ) : (
        <div class="tachyon-studio-grid">
          {groups.map((grp) => {
            const gid = entityId(grp);
            const refs = parseStringList(grp.source_refs).length + parseStringList(grp.primary_refs).length;
            const countries = parseStringList(grp.include_country_flags);
            return (
              <article key={gid} class={`tachyon-studio-card${isEnabled(grp) ? '' : ' is-disabled'}`} data-group-card={gid}>
                <div class="tachyon-studio-card__head">
                  <div>
                    <strong style={{ fontSize: '13px' }}>{entityLabel(grp)}</strong>
                    <div class="ty-muted mono" style={{ fontSize: '11px' }}>{gid}</div>
                  </div>
                  <div class="ty-row" style={{ gap: '4px' }}>
                    <span class="tachyon-studio-badge tachyon-studio-badge--proto">{asString(grp.fail_policy, 'last_alive')}</span>
                    <button type="button" class="btn btn-sm" aria-label={tr('Изменить', 'Edit')} onClick={() => openEditor(grp)}><IconEdit size={13} /></button>
                    <button type="button" class="btn btn-sm btn-danger" aria-label={tr('Удалить', 'Delete')} onClick={() => void handleDelete(grp)}><IconTrash size={13} /></button>
                  </div>
                </div>
                <div class="tachyon-studio-card__pipeline">
                  <span class="tachyon-studio-chip tabnum">{refs} {tr('ист.', 'src')}</span>
                  {countries.length > 0 && <span class="tachyon-studio-chip">{countries.join(', ')}</span>}
                </div>
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}
