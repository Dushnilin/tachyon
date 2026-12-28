import { useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { IconPlus } from '../../components/Icons';
import { ModalActions } from '../../components/Modal';
import { SearchableMultiSelect } from '../../components/SearchableMultiSelect';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { tr } from '../../i18n';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asString } from '../dashboard/helpers';
import {
  StudioCardActions,
  StudioNodeTable,
  StudioOrderControls,
  cloneRouteEntity,
  deleteRouteEntity,
  execRouteSave,
  matchGroupNodes,
  summarizeOutboundGroup,
  useSavedOrder,
} from './studioHelpers';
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
  const [detectCountry, setDetectCountry] = useState(
    asString(
      initial?.detect_server_country_mode || (initial?.detect_server_country === false ? 'disabled' : 'auto'),
    ),
  );
  const [sourceRefs, setSourceRefs] = useState<string[]>(() => parseStringList(initial?.source_refs));
  const [primaryRefs, setPrimaryRefs] = useState<string[]>(() => parseStringList(initial?.primary_refs));
  const [backupRefs, setBackupRefs] = useState<string[]>(() => parseStringList(initial?.backup_refs));
  const [incServers, setIncServers] = useState<string[]>(() => parseStringList(initial?.include_servers));
  const [excServers, setExcServers] = useState<string[]>(() => parseStringList(initial?.exclude_servers));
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
        include_servers: incServers,
        exclude_servers: excServers,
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
    [tr('Ссылки на источники пула', 'Pool source references'), sourceRefs, setSourceRefs],
    [tr('Основные источники', 'Primary sources'), primaryRefs, setPrimaryRefs],
    [tr('Резервные источники', 'Backup sources'), backupRefs, setBackupRefs],
  ];
  const textFields: Array<[string, string, (v: string) => void, string]> = [
    [tr('Включить флаги стран (ISO)', 'Include country flags (ISO)'), incFlags, setIncFlags, 'NL,DE'],
    [tr('Исключить флаги стран (ISO)', 'Exclude country flags (ISO)'), excFlags, setExcFlags, 'RU,CN'],
    [tr('Включить протоколы', 'Include protocols'), incProtos, setIncProtos, 'vless'],
    [tr('Исключить протоколы', 'Exclude protocols'), excProtos, setExcProtos, 'ss'],
    [tr('Включить транспорты', 'Include transports'), incTransports, setIncTransports, 'ws,grpc'],
    [tr('Исключить транспорты', 'Exclude transports'), excTransports, setExcTransports, 'tcp'],
    [tr('Включить типы защиты', 'Include security types'), incSecurity, setIncSecurity, 'reality,tls'],
    [tr('Исключить типы защиты', 'Exclude security types'), excSecurity, setExcSecurity, 'none'],
    [tr('Включить порты', 'Include ports'), incPorts, setIncPorts, '443,8443'],
    [tr('Исключить порты', 'Exclude ports'), excPorts, setExcPorts, '80'],
    [tr('Включить префиксы подписок', 'Include subscription prefixes'), incPrefixes, setIncPrefixes, 'VIP'],
    [tr('Исключить префиксы подписок', 'Exclude subscription prefixes'), excPrefixes, setExcPrefixes, 'TEST'],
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
      <div class="ty-schema-form">
        <SwitchRow label={tr('Включить', 'Enable')} checked={enabled} onChange={setEnabled} />
        <FormRow label={tr('Отображаемое имя', 'Display name')}>
          <input
            type="text"
            class="ty-input"
            data-group-name-input
            value={name}
            placeholder="EU Pool"
            onInput={(e) => setName((e.currentTarget as HTMLInputElement).value)}
          />
        </FormRow>
        <FormRow label={tr('Политика отказа', 'Fail policy')}>
          <Select
            value={failPolicy}
            onChange={setFailPolicy}
            options={[
              { value: 'last_alive', label: tr('Последний рабочий', 'Last alive') },
              { value: 'direct', label: tr('Напрямую', 'Direct') },
              { value: 'block', label: tr('Блокировать', 'Block') },
            ]}
          />
        </FormRow>
        <FormRow label={tr('Режим фильтрации', 'Filter mode')}>
          <Select
            value={filterMode}
            onChange={setFilterMode}
            options={[
              { value: 'disabled', label: tr('Отключено', 'Disabled') },
              { value: 'include', label: tr('Включить', 'Include') },
              { value: 'exclude', label: tr('Исключить', 'Exclude') },
              { value: 'mixed', label: tr('Смешанный', 'Mixed') },
            ]}
          />
        </FormRow>
        <FormRow label={tr('Определять страну сервера', 'Detect server country')}>
          <Select
            value={detectCountry}
            onChange={setDetectCountry}
            options={[
              { value: 'auto', label: tr('Автоматически', 'Auto') },
              { value: 'prefix', label: tr('По префиксу', 'By prefix') },
              { value: 'name', label: tr('По имени', 'By name') },
              { value: 'disabled', label: tr('Отключено', 'Disabled') },
            ]}
          />
        </FormRow>
        {refPickers.map(([lbl, vals, set]) => (
          <FormRow key={lbl} label={lbl}>
            <SearchableMultiSelect values={vals} choices={srcChoices} showChips onChange={set} />
          </FormRow>
        ))}
        <FormRow label={tr('Включить серверы', 'Include servers')}>
          <SearchableMultiSelect values={incServers} choices={poolNodeChoices} allowCustom showChips onChange={setIncServers} />
        </FormRow>
        <FormRow label={tr('Исключить серверы', 'Exclude servers')}>
          <SearchableMultiSelect values={excServers} choices={poolNodeChoices} allowCustom showChips onChange={setExcServers} />
        </FormRow>
        {textFields.map(([lbl, val, set, ph]) => (
          <FormRow key={lbl} label={lbl}>
            <input type="text" class="ty-input" placeholder={ph} value={val} onInput={(e) => set((e.currentTarget as HTMLInputElement).value)} />
          </FormRow>
        ))}
        <FormRow label={tr('Включить по регулярному выражению (Regex)', 'Include by regular expression (Regex)')}>
          <input type="text" class="ty-input mono" placeholder="(DE|NL).*10G" value={incRegex} onInput={(e) => setIncRegex((e.currentTarget as HTMLInputElement).value)} />
        </FormRow>
        <FormRow label={tr('Исключить по регулярному выражению (Regex)', 'Exclude by regular expression (Regex)')}>
          <input type="text" class="ty-input mono" placeholder="(slow|test)" value={excRegex} onInput={(e) => setExcRegex((e.currentTarget as HTMLInputElement).value)} />
        </FormRow>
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
  const { ordered, moveBy } = useSavedOrder('tachyon_outbound_groups_order_v1', groups, entityId);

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
              <h3 class="tachyon-studio-toolbar__title">{tr('Уровень 2: Группы узлов', 'Layer 2: Outbound Groups')}</h3>
              <p class="tachyon-studio-toolbar__subtitle">{tr('Фильтр узлов пула.', 'Filter pool servers.')}</p>
            </div>
            <div class="tachyon-studio-toolbar__actions">
              <button type="button" class="tachyon-studio-btn tachyon-studio-btn--primary" data-add-group onClick={() => openEditor(null)}>
                <IconPlus size={13} />
                <span>{tr('Добавить группу', 'Add group')}</span>
              </button>
            </div>
          </div>
        </div>

        {groups.length === 0 ? (
          <div class="tachyon-studio-panel">
            <div class="ty-muted" style={{ fontSize: '12.5px' }}>{tr('Группы не настроены.', 'No outbound groups configured.')}</div>
          </div>
        ) : (
          <div class="tachyon-studio-groups-grid">
            {ordered.map((grp, idx) => {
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
              const enabled = isEnabled(grp);

              return (
                <article
                  key={gid}
                  class={`tachyon-studio-card tachyon-studio-card--group${enabled ? '' : ' is-disabled'}${isOpen ? ' is-expanded' : ''}`}
                  data-group-card={gid}
                >
                  <div class="tachyon-studio-card__head">
                    <div class="tachyon-studio-card__identity">
                      <StudioOrderControls id={gid} index={idx} total={ordered.length} onMove={(dir) => moveBy(gid, dir)} />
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
                      {usedSecs.map((sName) => (
                        <span key={sName} class="tachyon-studio-chip tachyon-studio-chip--section">{sName}</span>
                      ))}
                      {usedBals.map((bName) => (
                        <span key={bName} class="tachyon-studio-chip tachyon-studio-chip--balancer">{bName}</span>
                      ))}
                      <StudioCardActions
                        onClone={() => void handleClone(grp)}
                        onEdit={() => openEditor(grp)}
                        onDelete={() => void handleDelete(grp)}
                        afterDelete={
                          <Switch
                            checked={enabled}
                            onChange={(next) =>
                              void execRouteSave(endpoints.groups.save({ ...grp, enabled: next })).then(
                                (ok) => ok && onChanged(),
                              )
                            }
                          />
                        }
                        expanded={isOpen}
                        onToggleExpand={() => setExpanded((prev) => ({ ...prev, [gid]: !prev[gid] }))}
                      />
                    </div>
                  </div>
                  {isOpen && (
                    <div class="tachyon-studio-source-inspector">
                      {matched.length === 0 ? (
                        <span class="ty-muted">{tr('Нет совпадений.', 'No matching nodes.')}</span>
                      ) : (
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
