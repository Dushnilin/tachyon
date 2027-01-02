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
import { appStore } from '../../store/appStore';
import { closeModal, openModal } from '../../store/modalStore';
import { showToast } from '../../store/toastStore';
import { asString } from '../dashboard/helpers';
import { getFieldDesc } from './fieldDescs';
import {
  StudioCardActions,
  StudioNodeTable,
  StudioOrderControls,
  cloneRouteEntity,
  deleteRouteEntity,
  execRouteSave,
  extractSourceNodes,
  matchGroupNodes,
  summarizeOutboundGroup,
  useSavedOrder,
} from './studioHelpers';
import {
  COMMON_COUNTRY_CHOICES,
  PORT_FILTER_CHOICES,
  PROTOCOL_FILTER_CHOICES,
  SECURITY_FILTER_CHOICES,
  TRANSPORT_FILTER_CHOICES,
  entityId,
  entityLabel,
  isEnabled,
  makeId,
  normalizeSourceType,
  parseStringList,
  readStoreEntities,
  sectionActionValue,
} from './types';

const NON_TUNNEL_SECTION_RE = /^(block|bypass|direct|dns|desync|hosts)$/;
const isPoolCapableSection = (s: JsonRecord) => {
  const act = asString(s.action).toLowerCase();
  const ct = asString(s.connection_type).toLowerCase();
  if (act === 'desync' || ct === 'desync') return false;
  return !NON_TUNNEL_SECTION_RE.test(sectionActionValue(s));
};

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
  const [draft, setDraft] = useState<JsonRecord>(() => {
    const out: JsonRecord = { ...(initial ?? {}) };
    for (const k of 'source_refs primary_refs backup_refs include_servers exclude_servers include_country_flags exclude_country_flags include_protocols exclude_protocols include_transports exclude_transports include_security_types exclude_security_types include_ports exclude_ports include_prefixes exclude_prefixes'.split(' ')) {
      out[k] = parseStringList(initial?.[k]);
    }
    const incFlags = parseStringList(initial?.include_country_flags);
    const incLegacy = parseStringList(initial?.include_countries);
    out.include_country_flags = incFlags.length > 0 ? incFlags : incLegacy;
    const excFlags = parseStringList(initial?.exclude_country_flags);
    const excLegacy = parseStringList(initial?.exclude_countries);
    out.exclude_country_flags = excFlags.length > 0 ? excFlags : excLegacy;
    const incRxArr = parseStringList(initial?.include_regex);
    const excRxArr = parseStringList(initial?.exclude_regex);
    const incRxRaw = asString(initial?.include_name_regex).trim();
    const excRxRaw = asString(initial?.exclude_name_regex).trim();
    return {
      ...out,
      name: asString(initial?.name),
      enabled: initial ? isEnabled(initial) : true,
      fail_policy: asString(initial?.fail_policy, 'last_alive'),
      filter_mode: asString(initial?.filter_mode, 'mixed'),
      detect_country: asString(
        initial?.detect_server_country_mode || (initial?.detect_server_country === false ? 'disabled' : 'auto'),
      ),
      include_name_regex: incRxRaw || (incRxArr.length === 1 ? incRxArr[0] : incRxArr.join('|')),
      exclude_name_regex: excRxRaw || (excRxArr.length === 1 ? excRxArr[0] : excRxArr.join('|')),
    };
  });
  const patch = (delta: JsonRecord) => setDraft((prev) => ({ ...prev, ...delta }));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');

  const storeSections = sections.length > 0 ? sections : readStoreEntities(appStore.getState().store).sections;
  const validSections = storeSections.filter((s) => Boolean(entityId(s)));
  const initialTargetSections = gid
    ? validSections
        .filter(
          (s) =>
            parseStringList(s.outbound_group_refs).includes(gid) ||
            parseStringList(s.outbound_source_refs).includes(gid),
        )
        .map((s) => entityId(s))
    : [];
  const [targetSections, setTargetSections] = useState<string[]>(initialTargetSections);
  const sectionChoices = validSections
    .filter(isPoolCapableSection)
    .map((s) => ({
      value: entityId(s),
      label: entityLabel(s),
    }));

  const srcChoices = sources
    .filter((s) => Boolean(entityId(s)) && normalizeSourceType(s.source_type) !== 'desync')
    .map((s) => ({
      value: entityId(s),
      label: entityLabel(s),
      badge: asString(s.source_type),
    }));
  const selectedSrcRefs = new Set([
    ...parseStringList(draft.source_refs),
    ...parseStringList(draft.primary_refs),
    ...parseStringList(draft.backup_refs),
  ]);
  const nodePoolSources =
    selectedSrcRefs.size > 0
      ? sources.filter((s) => selectedSrcRefs.has(entityId(s)))
      : sources;
  const poolNodeChoices = (() => {
    const seen = new Set<string>();
    const out: Array<{ value: string; label: string; badge?: string }> = [];
    for (const s of nodePoolSources) {
      for (const n of extractSourceNodes(s)) {
        const val = n.tag.trim();
        if (!val || seen.has(val)) continue;
        seen.add(val);
        out.push({
          value: val,
          label: val,
          badge: n.country || n.protocol || asString(s.source_type),
        });
      }
    }
    return out;
  })();

  const handleSave = async () => {
    const cleanName = asString(draft.name).trim();
    if (!cleanName) {
      setError(tr('Укажите название группы', 'Group name is required'));
      return;
    }
    setSaving(true);
    setError('');
    try {
      const dc = asString(draft.detect_country, 'auto');
      const cleanIncRegex = asString(draft.include_name_regex).trim();
      const cleanExcRegex = asString(draft.exclude_name_regex).trim();
      const payload: JsonRecord = {
        ...draft,
        id: isNew ? makeId('grp') : entityId(initial),
        name: cleanName,
        detect_server_country: dc !== 'disabled',
        detect_server_country_mode: dc === 'disabled' ? '' : dc,
        include_name_regex: cleanIncRegex,
        exclude_name_regex: cleanExcRegex,
        include_regex: cleanIncRegex ? [cleanIncRegex] : [],
        exclude_regex: cleanExcRegex ? [cleanExcRegex] : [],
      };
      delete payload.detect_country;
      const resp = await endpoints.groups.save(payload);
      if (resp.ok === false) {
        setError(asString(resp.error, tr('Ошибка сохранения', 'Save failed')));
        return;
      }
      const savedGid = asString(payload.id);
      const wantSet = new Set(targetSections);
      const initSet = new Set(initialTargetSections);
      const changed =
        wantSet.size !== initSet.size || [...wantSet].some((id) => !initSet.has(id));
      if (changed && savedGid) {
        for (const sec of validSections) {
          const sid = entityId(sec);
          const curRefs = parseStringList(sec.outbound_group_refs);
          const curSrcRefs = parseStringList(sec.outbound_source_refs);
          const has = curRefs.includes(savedGid);
          const hasSrc = curSrcRefs.includes(savedGid);
          const want = wantSet.has(sid);
          if (want !== has || (!want && hasSrc)) {
            const nextRefs = want ? [...curRefs, savedGid] : curRefs.filter((x) => x !== savedGid);
            const payloadSec: JsonRecord = { ...sec, outbound_group_refs: nextRefs };
            if (!want && hasSrc) {
              payloadSec.outbound_source_refs = curSrcRefs.filter((x) => x !== savedGid);
            }
            await endpoints.sections.save(payloadSec);
          }
        }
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

  const fm = asString(draft.filter_mode, 'include');
  const showInc = fm === 'include' || fm === 'mixed';
  const showExc = fm === 'exclude' || fm === 'mixed';
  const multiFields: Array<[string, string, Array<{ value: string; label: string; badge?: string }>, boolean, boolean]> = [
    ['source_refs', tr('Ссылки на источники пула', 'Pool source references'), srcChoices, false, true],
    ['primary_refs', tr('Основные источники', 'Primary sources'), srcChoices, false, true],
    ['backup_refs', tr('Резервные источники', 'Backup sources'), srcChoices, false, true],
    ['include_servers', tr('Включить серверы', 'Include servers'), poolNodeChoices, true, showInc],
    ['exclude_servers', tr('Исключить серверы', 'Exclude servers'), poolNodeChoices, true, showExc],
    ['include_country_flags', tr('Включить флаги стран (ISO)', 'Include country flags (ISO)'), COMMON_COUNTRY_CHOICES, true, showInc],
    ['exclude_country_flags', tr('Исключить флаги стран (ISO)', 'Exclude country flags (ISO)'), COMMON_COUNTRY_CHOICES, true, showExc],
    ['include_protocols', tr('Включить протоколы', 'Include protocols'), PROTOCOL_FILTER_CHOICES, true, showInc],
    ['exclude_protocols', tr('Исключить протоколы', 'Exclude protocols'), PROTOCOL_FILTER_CHOICES, true, showExc],
    ['include_transports', tr('Включить транспорты', 'Include transports'), TRANSPORT_FILTER_CHOICES, true, showInc],
    ['exclude_transports', tr('Исключить транспорты', 'Exclude transports'), TRANSPORT_FILTER_CHOICES, true, showExc],
    ['include_security_types', tr('Включить типы защиты', 'Include security types'), SECURITY_FILTER_CHOICES, true, showInc],
    ['exclude_security_types', tr('Исключить типы защиты', 'Exclude security types'), SECURITY_FILTER_CHOICES, true, showExc],
    ['include_ports', tr('Включить порты', 'Include ports'), PORT_FILTER_CHOICES, true, showInc],
    ['exclude_ports', tr('Исключить порты', 'Exclude ports'), PORT_FILTER_CHOICES, true, showExc],
  ];

  return (
    <div class="ty-stack" data-outbound-group-modal>
      {error && <div role="alert" class="badge badge-danger">{error}</div>}
      <div class="ty-schema-form">
        <SwitchRow label={tr('Включить', 'Enable')} desc={getFieldDesc('enabled')} checked={Boolean(draft.enabled)} onChange={(v) => patch({ enabled: v })} />
        <FormRow label={tr('Отображаемое имя', 'Display name')} desc={getFieldDesc('name')}>
          <input
            type="text"
            class="ty-input"
            data-group-name-input
            value={asString(draft.name)}
            placeholder="EU Pool"
            onInput={(e) => patch({ name: (e.currentTarget as HTMLInputElement).value })}
          />
        </FormRow>
        {sectionChoices.length > 0 && (
          <FormRow label={tr('Используется в секциях', 'Used in sections')} dataField="_target_sections">
            <SearchableMultiSelect
              values={targetSections}
              choices={sectionChoices}
              showChips
              placeholder={tr('Выберите секции…', 'Select sections…')}
              onChange={setTargetSections}
            />
          </FormRow>
        )}
        <FormRow label={tr('Политика отказа', 'Fail policy')} desc={getFieldDesc('fail_policy')}>
          <Select
            value={asString(draft.fail_policy, 'last_alive')}
            onChange={(v) => patch({ fail_policy: v })}
            options={[
              { value: 'last_alive', label: tr('Последний рабочий', 'Last alive') },
              { value: 'direct', label: tr('Напрямую', 'Direct') },
              { value: 'block', label: tr('Блокировать', 'Block') },
            ]}
          />
        </FormRow>
        <FormRow label={tr('Режим фильтрации', 'Filter mode')} desc={getFieldDesc('section_filter_mode')}>
          <Select
            value={fm}
            onChange={(v) => patch({ filter_mode: v })}
            options={[
              { value: 'disabled', label: tr('Отключено', 'Disabled') },
              { value: 'include', label: tr('Включить', 'Include') },
              { value: 'exclude', label: tr('Исключить', 'Exclude') },
              { value: 'mixed', label: tr('Смешанный', 'Mixed') },
            ]}
          />
        </FormRow>
        <FormRow label={tr('Определять страну сервера', 'Detect server country')} desc={getFieldDesc('detect_country')}>
          <Select
            value={asString(draft.detect_country, 'auto')}
            onChange={(v) => patch({ detect_country: v })}
            options={[
              { value: 'auto', label: tr('Автоматически', 'Auto') },
              { value: 'prefix', label: tr('По префиксу', 'By prefix') },
              { value: 'name', label: tr('По имени', 'By name') },
              { value: 'disabled', label: tr('Отключено', 'Disabled') },
            ]}
          />
        </FormRow>
        {multiFields.filter(([, , , , show]) => show).map(([k, lbl, choices, custom]) => (
          <FormRow key={k} label={lbl} desc={getFieldDesc(k)} dataField={k}>
            <SearchableMultiSelect values={parseStringList(draft[k])} choices={choices} allowCustom={custom} showChips onChange={(next) => patch({ [k]: next })} />
          </FormRow>
        ))}
        {showInc && (
          <>
            <FormRow label={tr('Включить префиксы подписок', 'Include subscription prefixes')} desc={getFieldDesc('include_prefixes')} dataField="include_prefixes">
              <SearchableMultiSelect
                values={parseStringList(draft.include_prefixes)}
                choices={sources
                  .map((s) => asString(s.node_prefix).trim())
                  .filter(Boolean)
                  .filter((v, i, a) => a.indexOf(v) === i)
                  .map((v) => ({ value: v, label: v }))}
                allowCustom
                showChips
                placeholder="VIP"
                onChange={(next) => patch({ include_prefixes: next })}
              />
            </FormRow>
            <FormRow label={tr('Включить по регулярному выражению (Regex)', 'Include by regular expression (Regex)')} desc={getFieldDesc('include_name_regex')}>
              <input type="text" class="ty-input mono" placeholder="(DE|NL).*10G" value={asString(draft.include_name_regex)} onInput={(e) => patch({ include_name_regex: (e.currentTarget as HTMLInputElement).value })} />
            </FormRow>
          </>
        )}
        {showExc && (
          <>
            <FormRow label={tr('Исключить префиксы подписок', 'Exclude subscription prefixes')} desc={getFieldDesc('exclude_prefixes')} dataField="exclude_prefixes">
              <SearchableMultiSelect
                values={parseStringList(draft.exclude_prefixes)}
                choices={sources
                  .map((s) => asString(s.node_prefix).trim())
                  .filter(Boolean)
                  .filter((v, i, a) => a.indexOf(v) === i)
                  .map((v) => ({ value: v, label: v }))}
                allowCustom
                showChips
                placeholder="TEST"
                onChange={(next) => patch({ exclude_prefixes: next })}
              />
            </FormRow>
            <FormRow label={tr('Исключить по регулярному выражению (Regex)', 'Exclude by regular expression (Regex)')} desc={getFieldDesc('exclude_name_regex')}>
              <input type="text" class="ty-input mono" placeholder="(slow|test)" value={asString(draft.exclude_name_regex)} onInput={(e) => patch({ exclude_name_regex: (e.currentTarget as HTMLInputElement).value })} />
            </FormRow>
          </>
        )}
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
              <span class="tachyon-studio-kicker">{tr('ФИЛЬТРАЦИЯ СЕРВЕРОВ · УРОВЕНЬ 2', 'SERVER FILTERING • LAYER 2')}</span>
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
            <div class="ty-muted ty-f125">{tr('Группы не настроены.', 'No outbound groups configured.')}</div>
          </div>
        ) : (
          <div class="tachyon-studio-groups-grid">
            {ordered.map((grp, idx) => {
              const gid = entityId(grp);
              const matched = matchGroupNodes(grp, sources);
              const summaryParts = summarizeOutboundGroup(grp, sources);
              const usedSecs = sections
                .filter(
                  (s) =>
                    parseStringList(s.outbound_group_refs).includes(gid) ||
                    parseStringList(s.outbound_source_refs).includes(gid),
                )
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
                          <span class="tachyon-studio-badge tachyon-studio-badge--proto">{tr('ГРУППА ФИЛЬТРОВ', 'FILTER GROUP')}</span>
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
                              void execRouteSave(
                                () => endpoints.groups.save({ ...grp, enabled: next }),
                                undefined,
                                undefined,
                                { busyKey: gid },
                              ).then((ok) => ok && onChanged())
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
