import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { IconPlus } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asString } from '../dashboard/helpers';
import { StudioCardActions, StudioNodeTable, cloneRouteEntity, deleteRouteEntity, matchGroupNodes, summarizeOutboundGroup } from './studioHelpers';
import { entityId, entityLabel, isEnabled, makeId, parseStringList } from './types';

function GroupEditorModal({
  modalId,
  initial,
  sources,
  sections,
  onSaved,
}: {
  modalId: string;
  initial: JsonRecord | null;
  sources: JsonRecord[];
  sections: JsonRecord[];
  onSaved: () => void;
}) {
  const isNew = !initial;
  const gid = initial ? entityId(initial) : '';
  const [name, setName] = useState(asString(initial?.name));
  const [enabled, setEnabled] = useState(initial ? isEnabled(initial) : true);
  const [failPolicy, setFailPolicy] = useState(asString(initial?.fail_policy, 'last_alive'));
  const [filterMode, setFilterMode] = useState(asString(initial?.filter_mode, 'include'));
  const [detectCountry, setDetectCountry] = useState(asString(initial?.detect_server_country_mode || (initial?.detect_server_country === false ? 'disabled' : 'auto')));
  const [sourceRefs, setSourceRefs] = useState<string[]>(() => parseStringList(initial?.source_refs));
  const [primaryRefs, setPrimaryRefs] = useState<string[]>(() => parseStringList(initial?.primary_refs));
  const [backupRefs, setBackupRefs] = useState<string[]>(() => parseStringList(initial?.backup_refs));
  const [incOutbounds, setIncOutbounds] = useState<string[]>(() => parseStringList(initial?.include_outbounds));
  const [excOutbounds, setExcOutbounds] = useState<string[]>(() => parseStringList(initial?.exclude_outbounds));
  const [incFlags, setIncFlags] = useState(() => parseStringList(initial?.include_country_flags).join(', '));
  const [excFlags, setExcFlags] = useState(() => parseStringList(initial?.exclude_country_flags).join(', '));
  const [incProtos, setIncProtos] = useState(() => parseStringList(initial?.include_protocols).join(', '));
  const [excProtos, setExcProtos] = useState(() => parseStringList(initial?.exclude_protocols).join(', '));
  const [incTransports, setIncTransports] = useState(() => parseStringList(initial?.include_transports).join(', '));
  const [excTransports, setExcTransports] = useState(() => parseStringList(initial?.exclude_transports).join(', '));
  const [incSecurity, setIncSecurity] = useState(() => parseStringList(initial?.include_security_types).join(', '));
  const [excSecurity, setExcSecurity] = useState(() => parseStringList(initial?.exclude_security_types).join(', '));
  const [incPorts, setIncPorts] = useState(() => parseStringList(initial?.include_ports).join(', '));
  const [excPorts, setExcPorts] = useState(() => parseStringList(initial?.exclude_ports).join(', '));
  const [incPrefixes, setIncPrefixes] = useState(() => parseStringList(initial?.include_prefixes).join(', '));
  const [excPrefixes, setExcPrefixes] = useState(() => parseStringList(initial?.exclude_prefixes).join(', '));
  const [incRegex, setIncRegex] = useState(() => asString(initial?.include_name_regex));
  const [excRegex, setExcRegex] = useState(() => asString(initial?.exclude_name_regex));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const srcChoices = sources.map((s) => ({
    value: entityId(s),
    label: entityLabel(s),
    badge: asString(s.source_type),
  }));
  const poolNodeChoices = sources.flatMap((s) => {
    const nodes = Array.isArray(s.cached_nodes) ? (s.cached_nodes as JsonRecord[]) : [];
    return nodes.map((n, i) => {
      const val = asString(n.tag || n.name || `${entityId(s)}_${i + 1}`);
      return { value: val, label: asString(n.name || n.tag, val), badge: asString(n.country || s.source_type) };
    });
  });
  const usedInSections = gid
    ? sections
        .filter((s) => parseStringList(s.outbound_source_refs).includes(gid))
        .map((s) => entityLabel(s))
    : [];

  const handleSave = async () => {
    const cleanName = name.trim();
    if (!cleanName) {
      setError(tr('Укажите название группы', 'Group name is required'));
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
        detect_server_country: detectCountry !== 'disabled',
        detect_server_country_mode: detectCountry === 'disabled' ? '' : detectCountry,
        source_refs: sourceRefs,
        primary_refs: primaryRefs,
        backup_refs: backupRefs,
        include_outbounds: incOutbounds,
        exclude_outbounds: excOutbounds,
        include_country_flags: parseStringList(incFlags),
        exclude_country_flags: parseStringList(excFlags),
        include_protocols: parseStringList(incProtos),
        exclude_protocols: parseStringList(excProtos),
        include_transports: parseStringList(incTransports),
        exclude_transports: parseStringList(excTransports),
        include_security_types: parseStringList(incSecurity),
        exclude_security_types: parseStringList(excSecurity),
        include_ports: parseStringList(incPorts),
        exclude_ports: parseStringList(excPorts),
        include_prefixes: parseStringList(incPrefixes),
        exclude_prefixes: parseStringList(excPrefixes),
        include_name_regex: incRegex.trim(),
        exclude_name_regex: excRegex.trim(),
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
    [tr('Страны (вкл)', 'Include countries'), incFlags, setIncFlags, 'NL,DE'],
    [tr('Страны (искл)', 'Exclude countries'), excFlags, setExcFlags, 'RU,CN'],
    [tr('Протоколы (вкл)', 'Include protocols'), incProtos, setIncProtos, 'vless'],
    [tr('Протоколы (искл)', 'Exclude protocols'), excProtos, setExcProtos, 'ss'],
    [tr('Транспорт (вкл)', 'Include transports'), incTransports, setIncTransports, 'ws,grpc'],
    [tr('Транспорт (искл)', 'Exclude transports'), excTransports, setExcTransports, 'tcp'],
    [tr('Security (вкл)', 'Include security'), incSecurity, setIncSecurity, 'reality,tls'],
    [tr('Security (искл)', 'Exclude security'), excSecurity, setExcSecurity, 'none'],
    [tr('Порты (вкл)', 'Include ports'), incPorts, setIncPorts, '443,8443'],
    [tr('Порты (искл)', 'Exclude ports'), excPorts, setExcPorts, '80'],
    [tr('Префиксы (вкл)', 'Include prefixes'), incPrefixes, setIncPrefixes, 'VIP'],
    [tr('Префиксы (искл)', 'Exclude prefixes'), excPrefixes, setExcPrefixes, 'TEST'],
  ];

  return (
    <div class="ty-stack" data-outbound-group-modal>
      {error && <div role="alert" class="badge badge-danger">{error}</div>}
      {usedInSections.length > 0 && (
        <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }} data-group-used-sections>
          <span class="ty-subtle" style={{ fontSize: '12px' }}>{tr('Используется в секциях:', 'Used in sections:')}</span>
          {usedInSections.map((sName) => (
            <span key={sName} class="tachyon-studio-chip tachyon-studio-chip--section">{sName}</span>
          ))}
        </div>
      )}
      <div class="ty-quick-template-grid">
        <label class="ty-stack" style={{ gap: '4px' }}>
          <span style={{ fontSize: '12px' }}>{tr('Название', 'Name')}</span>
          <input type="text" class="ty-input" data-group-name-input value={name} placeholder="EU Pool" onInput={(e) => setName((e.currentTarget as HTMLInputElement).value)} />
        </label>
        {([
          [tr('Политика отказа', 'Fail policy'), failPolicy, setFailPolicy, ['last_alive', 'direct', 'block']],
          [tr('Фильтр', 'Filter mode'), filterMode, setFilterMode, ['disabled', 'include', 'exclude', 'mixed']],
          [tr('Определение страны', 'Detect country'), detectCountry, setDetectCountry, ['auto', 'prefix', 'name', 'disabled']],
        ] as const).map(([lbl, val, set, opts]) => (
          <label key={lbl} class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{lbl}</span>
            <Select value={val} onChange={set} options={opts.map((o) => ({ value: o, label: o }))} />
          </label>
        ))}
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
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span class="mono" style={{ fontSize: '11.5px' }}>include_outbounds</span>
          <SearchableMultiSelect values={incOutbounds} choices={poolNodeChoices} allowCustom showChips onChange={setIncOutbounds} />
        </div>
        <div class="ty-stack" style={{ gap: '4px' }}>
          <span class="mono" style={{ fontSize: '11.5px' }}>exclude_outbounds</span>
          <SearchableMultiSelect values={excOutbounds} choices={poolNodeChoices} allowCustom showChips onChange={setExcOutbounds} />
        </div>
      </div>
      <div class="ty-quick-template-grid">
        {textFields.map(([lbl, val, set, ph]) => (
          <label key={lbl} class="ty-stack" style={{ gap: '4px' }}>
            <span style={{ fontSize: '12px' }}>{lbl}</span>
            <input type="text" class="ty-input" placeholder={ph} value={val} onInput={(e) => set((e.currentTarget as HTMLInputElement).value)} />
          </label>
        ))}
      </div>
      <div class="ty-quick-template-grid">
        <input
          type="text"
          class="ty-input mono"
          placeholder="Include regex: (DE|NL).*10G"
          value={incRegex}
          onInput={(e) => setIncRegex((e.currentTarget as HTMLInputElement).value)}
        />
        <input
          type="text"
          class="ty-input mono"
          placeholder="Exclude regex: (slow|test)"
          value={excRegex}
          onInput={(e) => setExcRegex((e.currentTarget as HTMLInputElement).value)}
        />
      </div>
      <ModalActions>
        <button type="button" class="btn" onClick={() => closeModal(modalId)}>{tr('Отмена', 'Cancel')}</button>
        <button type="button" class="btn btn-primary" disabled={saving} data-group-save onClick={() => void handleSave()}>
          {tr('Сохранить', 'Save')}
        </button>
      </ModalActions>
    </div>
  );
}

export function OutboundGroupsPanel({
  groups,
  sources,
  sections = [],
  balancers = [],
  onChanged,
}: {
  groups: JsonRecord[];
  sources: JsonRecord[];
  sections?: JsonRecord[];
  balancers?: JsonRecord[];
  onChanged: () => void;
}) {
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});

  const openEditor = (grp: JsonRecord | null) => {
    openModal({
      id: 'outbound-group-editor',
      title: grp ? entityLabel(grp) : tr('Новая группа', 'New group'),
      size: 'lg',
      content: <GroupEditorModal modalId="outbound-group-editor" initial={grp} sources={sources} sections={sections} onSaved={onChanged} />,
    });
  };

  const handleClone = (grp: JsonRecord) =>
    void cloneRouteEntity(grp, 'grp', endpoints.groups.save, tr('Группа клонирована', 'Group cloned')).then((ok) => ok && onChanged());

  const handleDelete = (grp: JsonRecord) =>
    void deleteRouteEntity(tr('Удалить группу?', 'Delete group?'), entityLabel(grp), () => endpoints.groups.delete(entityId(grp)), tr('Удалено', 'Deleted')).then((ok) => ok && onChanged());

  return (
    <div class="tachyon-studio-aux-stack">
      <div class="tachyon-studio-deck tachyon-studio-deck--outbound-groups" data-outbound-groups-panel>
        <div class="tachyon-studio-toolbar">
          <div class="tachyon-studio-toolbar__top">
            <div class="tachyon-studio-toolbar__titles">
              <span class="tachyon-studio-kicker">SERVER FILTERING • LAYER 2</span>
              <h3 class="tachyon-studio-toolbar__title">
                {tr('Уровень 2: Группы узлов', 'Layer 2: Outbound Groups')}
              </h3>
            </div>
            <div class="tachyon-studio-toolbar__actions">
              <button
                type="button"
                class="tachyon-studio-btn tachyon-studio-btn--primary"
                data-add-group
                onClick={() => openEditor(null)}
              >
                <IconPlus size={13} />
                <span>{tr('Добавить группу', 'Add group')}</span>
              </button>
            </div>
          </div>
        </div>

        {groups.length === 0 ? (
          <div class="tachyon-studio-panel">
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>
              {tr('Группы не настроены.', 'No outbound groups configured.')}
            </div>
          </div>
        ) : (
          <div class="tachyon-studio-groups-grid">
            {groups.map((grp) => {
              const gid = entityId(grp);
              const matched = matchGroupNodes(grp, sources);
              const summaryParts = summarizeOutboundGroup(grp, sources);
              const usedSecs = sections
                .filter((s) => parseStringList(s.outbound_source_refs).includes(gid))
                .map((s) => entityLabel(s));
              const usedBals = balancers
                .filter((b) => parseStringList(b.outbound_group_levels).includes(gid))
                .map((b) => entityLabel(b));
              const isOpen = Boolean(expanded[gid]);

              return (
                <article
                  key={gid}
                  class={`tachyon-studio-card tachyon-studio-card--group${isEnabled(grp) ? '' : ' is-disabled'}${isOpen ? ' is-expanded' : ''}`}
                  data-group-card={gid}
                >
                  <div class="tachyon-studio-card__head">
                    <div class="tachyon-studio-card__identity">
                      <div class="tachyon-studio-card__title-wrap">
                        <div class="tachyon-studio-card__title-row">
                          <span class="tachyon-studio-card__title">{entityLabel(grp)}</span>
                          <span class="tachyon-studio-badge tachyon-studio-badge--proto">FILTER GROUP</span>
                          <span class="tachyon-studio-badge tachyon-studio-badge--proxy tabnum">
                            {tr('Узлов:', 'Nodes:')} {matched.length}
                          </span>
                        </div>
                        <div class="tachyon-studio-card__sid">{summaryParts.join(' • ') || tr('Все узлы', 'All nodes')}</div>
                      </div>
                    </div>
                    <div class="tachyon-studio-card__head-right">
                      {usedSecs.map((name) => (
                        <span key={name} class="tachyon-studio-chip tachyon-studio-chip--section">{name}</span>
                      ))}
                      {usedBals.map((name) => (
                        <span key={name} class="tachyon-studio-chip tachyon-studio-chip--balancer">{name}</span>
                      ))}
                      <StudioCardActions
                        onClone={() => void handleClone(grp)}
                        onEdit={() => openEditor(grp)}
                        onDelete={() => void handleDelete(grp)}
                        expanded={isOpen}
                        onToggleExpand={() => setExpanded((prev) => ({ ...prev, [gid]: !prev[gid] }))}
                      />
                    </div>
                  </div>
                  {isOpen && (
                    <div class="tachyon-studio-source-inspector">
                      {matched.length === 0 ? <span class="ty-muted">{tr('Нет совпадений.', 'No matching nodes.')}</span> : (
                        <StudioNodeTable nodes={matched.map((n, i) => ({ ...n, origIdx: i + 1 }))} />
                      )}
                    </div>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
