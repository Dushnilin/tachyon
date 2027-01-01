/* @tachyon-full-only:start */
import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
/* @tachyon-full-only:end */
import type { JsonRecord } from '../../api/types';
import { Combobox } from '../../components/Combobox';
import { DynamicList } from '../../components/DynamicList';
import { FormRow, SwitchRow } from '../../components/FormRow';
import { Select } from '../../components/Select';
import { tr } from '../../i18n';
import { asBool, asNumber, asString } from '../dashboard/helpers';
import { ClientHelloPreview } from './ClientHelloPreview';
import { getFieldDesc } from './fieldDescs';
/* @tachyon-full-only:start */
import { openStrategyFuzzerModal } from '../analytics/diagnostic/StrategyFuzzerModal';
/* @tachyon-full-only:end */
import {
  FAKE_SNI_SUGGESTIONS,
  getDesyncFoolingOptions,
  getDesyncModes,
  getDesyncPresets,
  normalizeKeepSocket,
  parseStringList,
} from './types';

const DESYNC_FAKE_RE = /^(auto|custom|fake_split|fake_disorder|fake)$/;
const DESYNC_FOOLING_RE = /^(auto|custom|fake_split|fake_disorder|multi_disorder|fake)$/;
const DESYNC_TUNE_RE = /^(auto|custom|fake_split|fake_disorder|multi_disorder)$/;
const DESYNC_SPLIT_RE = /^(auto|custom|fake_split|fake_disorder|multi_disorder|multi_split|tlsrec|disorder|split|oob)$/;
const DESYNC_UDP_RE = /^(auto|custom|discord|gt1|gt2|gt3|gt4)$/;
const getSplitPosOptions = () => [
  { value: '', label: tr('Авто (midsld)', 'Auto (midsld)') },
  { value: 'midsld', label: tr('Середина домена (midsld)', 'Middle of SLD (midsld)') },
  { value: 'sni', label: tr('Начало SNI (sni)', 'Start of SNI (sni)') },
  { value: 'sniext+1', label: 'sniext+1' },
  { value: 'host+1', label: 'host+1' },
  { value: 'midsld-2', label: 'midsld-2' },
  { value: 'midsld+2', label: 'midsld+2' },
  { value: 'endhost-1', label: 'endhost-1' },
  { value: 'extlen', label: 'extlen' },
  { value: '1', label: '1' },
  { value: '2', label: '2' },
  { value: '3', label: '3' },
  { value: '1,midsld', label: '1,midsld' },
  { value: '1,sniext+1', label: '1,sniext+1' },
  { value: '1,sniext+1,midsld', label: '1,sniext+1,midsld' },
];

export interface DesyncFieldsProps {
  draft: JsonRecord;
  patch: (delta: JsonRecord) => void;
  ttlKey: 'desync_fake_ttl' | 'desync_ttl';
  udpFakeKey: 'desync_udp_fake' | 'desync_quic_fake';
  fuzzerBtnAttr?: boolean;
  linkedSourceNames?: string[];
}

export function DesyncFields({
  draft,
  patch,
  ttlKey,
  udpFakeKey,
  fuzzerBtnAttr,
  linkedSourceNames,
}: DesyncFieldsProps) {
  const preset = asString(draft.desync_preset, 'auto') || 'auto';
  const isCustom = preset === 'custom';
  const udpFakeOn = asBool(draft[udpFakeKey], true);
  /* @tachyon-full-only:start */
  const [domOpen, setDomOpen] = useState(false);
  const [domLoading, setDomLoading] = useState(false);
  const [domQuery, setDomQuery] = useState('');
  const [domClass, setDomClass] = useState('');
  const [domRows, setDomRows] = useState<Array<{
    host: string;
    tier: number;
    mode: string;
    recipe_label: string;
    verified_32k: boolean;
    consecutive_fails: number;
  }>>([]);

  const loadDesyncDomains = async () => {
    const fn = endpoints.diagnostics?.desyncDomains;
    if (typeof fn !== 'function') return;
    setDomLoading(true);
    try {
      const resp = await fn();
      const prof = resp.profile && typeof resp.profile === 'object' ? (resp.profile as JsonRecord) : null;
      setDomClass(asString(prof?.transport_class, 'unknown'));
      const raw = Array.isArray(resp.domains) ? (resp.domains as JsonRecord[]) : [];
      setDomRows(
        raw.map((d) => ({
          host: asString(d.host),
          tier: asNumber(d.tier, 0),
          mode: asString(d.mode),
          recipe_label: asString(d.recipe_label),
          verified_32k: asBool(d.verified_32k, false),
          consecutive_fails: asNumber(d.consecutive_fails, 0),
        })).filter((d) => Boolean(d.host)),
      );
    } catch {
      setDomRows([]);
    } finally {
      setDomLoading(false);
    }
  };

  useEffect(() => {
    if (domOpen && domRows.length === 0 && !domLoading) {
      void loadDesyncDomains();
    }
  }, [domOpen]);

  const resetDesyncDomain = async (host?: string) => {
    const fn = endpoints.diagnostics?.deleteDesyncDomain;
    if (typeof fn !== 'function') return;
    await fn(host ? { host } : undefined).catch(() => undefined);
    await loadDesyncDomains();
  };
  /* @tachyon-full-only:end */

  const rowTxt = (k: string, lbl: string, ph?: string, cls = '', df?: string, val?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input
        type="text"
        class={`ty-input${cls ? ` ${cls}` : ''}`}
        data-field={df}
        value={val ?? asString(draft[k])}
        placeholder={ph}
        onInput={(e) => patch({ [k]: (e.currentTarget as HTMLInputElement).value })}
      />
    </FormRow>
  );
  const rowNum = (k: string, lbl: string, max: number, ph?: string, df?: string, min = 0) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input
        type="number"
        min={min}
        max={max}
        class="ty-input ty-tabnum"
        data-field={df}
        value={asNumber(draft[k], 0) || ''}
        placeholder={ph}
        onInput={(e) => {
          const raw = (e.currentTarget as HTMLInputElement).value.trim();
          patch({ [k]: raw === '' ? 0 : Math.min(max, Math.max(min, Number(raw) || 0)) });
        }}
      />
    </FormRow>
  );
  const rowSw = (k: string, lbl: string, def = false) => (
    <SwitchRow key={k} label={lbl} desc={getFieldDesc(k)} checked={asBool(draft[k], def)} onChange={(next) => patch({ [k]: next })} />
  );

  const numRows: Array<[string, string, string, number, boolean, number]> = [
    [ttlKey, tr('TTL подставного пакета', 'Fake packet TTL'), '4', 64, DESYNC_FAKE_RE.test(preset), 1],
    ['desync_repeats', tr('Повторы подставного пакета', 'Fake packet repeats'), '2', 20, DESYNC_FAKE_RE.test(preset), 1],
    ['desync_split_delay_ms', tr('Задержка между фрагментами (мс)', 'Split delay (ms)'), '2', 500, preset === 'auto' || isCustom, 0],
    ['desync_seqovl', tr('Перекрытие SEQ (байт)', 'SEQ overlap (bytes)'), '0', 1400, isCustom, 0],
    ['desync_wsize', tr('Размер окна TCP', 'TCP window size'), '', 65535, isCustom, 0],
  ];

  return (
    <>
      {linkedSourceNames && linkedSourceNames.length > 0 && (
        <div class="ty-device-card" style={{ fontSize: '12.5px', color: 'var(--text2)' }}>
          {tr('Источник Desync из «Серверы»: ', 'Desync source from "Servers": ')}
          <strong>{linkedSourceNames.join(', ')}</strong>
        </div>
      )}
      <FormRow label={tr('Пресет Desync', 'Desync preset')} desc={getFieldDesc('desync_preset')}>
        <Select value={preset} onChange={(val) => patch({ desync_preset: val })} options={getDesyncPresets()} />
      </FormRow>
      {isCustom && (
        <FormRow label={tr('Режим Desync', 'Desync mode')} desc={getFieldDesc('desync_mode')}>
          <Select value={asString(draft.desync_mode, 'fake_split')} onChange={(val) => patch({ desync_mode: val })} options={getDesyncModes()} />
        </FormRow>
      )}
      {DESYNC_FOOLING_RE.test(preset) && (
        <FormRow label={tr('Модификация подставного пакета (Fooling)', 'Fake packet fooling')} desc={getFieldDesc('desync_fooling')}>
          <Select value={asString(draft.desync_fooling)} onChange={(val) => patch({ desync_fooling: val })} options={getDesyncFoolingOptions()} />
        </FormRow>
      )}
      {DESYNC_TUNE_RE.test(preset) && rowSw('desync_auto_tune', tr('Адаптивное автообучение (Adaptive 3.0)', 'Adaptive 3.0 auto-learning'), true)}
      {DESYNC_SPLIT_RE.test(preset) && (
        <FormRow label={tr('Позиция разделения', 'Split position')} desc={getFieldDesc('desync_split_pos')}>
          <Combobox
            inputDataField="desync_split_pos"
            value={asString(draft.desync_split_pos, 'midsld')}
            options={getSplitPosOptions()}
            placeholder="midsld"
            onChange={(val) => patch({ desync_split_pos: val })}
          />
        </FormRow>
      )}
      {DESYNC_FAKE_RE.test(preset) && (
        <FormRow label={tr('SNI подставного пакета', 'Fake packet SNI')} desc={getFieldDesc('desync_fake_sni')}>
          <Combobox
            value={asString(draft.desync_fake_sni)}
            options={FAKE_SNI_SUGGESTIONS.map((sni) => ({ value: sni, label: sni }))}
            placeholder="ya.ru"
            onChange={(val) => patch({ desync_fake_sni: val })}
          />
        </FormRow>
      )}
      {isCustom && (
        <FormRow label={tr('Пул SNI для ротации', 'SNI rotation pool')} desc={getFieldDesc('desync_sni_pool')}>
          <DynamicList values={parseStringList(draft.desync_sni_pool)} placeholder="ya.ru" onChange={(next) => patch({ desync_sni_pool: next })} />
        </FormRow>
      )}
      {numRows.filter(([, , , , show]) => show).map(([k, label, ph, max, , min]) => rowNum(k, label, max, ph, k, min))}
      {isCustom && (
        <FormRow label={tr('Масштаб окна TCP (wscale)', 'TCP window scale (wscale)')} desc={getFieldDesc('desync_wscale')}>
          <input
            type="number"
            min={0}
            max={14}
            class="ty-input ty-tabnum"
            data-field="desync_wscale"
            placeholder="0..14"
            value={draft.desync_wscale === '' || draft.desync_wscale == null ? '' : String(draft.desync_wscale)}
            onInput={(e) => {
              const raw = (e.currentTarget as HTMLInputElement).value.trim();
              patch({ desync_wscale: raw === '' ? null : Math.min(14, Math.max(0, Number(raw) || 0)) });
            }}
          />
        </FormRow>
      )}
      {rowTxt('desync_opts', tr('Дополнительные параметры Desync', 'Extra Desync flags'), 'quic_mode=reject', 'mono', 'desync_opts')}
      {(isCustom || preset === 'fake_split' || preset === 'fake_disorder') &&
        rowSw('desync_tlsrec_first', tr('Сначала фрагментация TLS-записи', 'Split TLS record first'))}
      {isCustom && (
        <>
          {rowSw('desync_host_fake', 'HostFake')}
          {rowSw('desync_syndata', tr('Данные в SYN-пакете', 'Data in SYN packet'))}
          {rowSw('desync_ipfrag', tr('Фрагментация IP-пакетов', 'IP packet fragmentation'))}
          {rowTxt('desync_fake_payload', 'TCP payload (HEX / file:.bin)', '0x1603... / file:/etc/tachyon/tls.bin', 'mono', undefined, asString(draft.desync_fake_payload || draft.desync_fake_tls))}
        </>
      )}
      {DESYNC_UDP_RE.test(preset) &&
        rowSw(udpFakeKey, tr('Подставные UDP-пакеты (QUIC / голос)', 'Fake UDP packets (QUIC / voice)'), true)}
      {udpFakeOn && DESYNC_UDP_RE.test(preset) && (
        <>
          {rowNum('desync_udp_repeats', tr('Повторы UDP-пакета', 'UDP packet repeats'), 20, undefined, undefined, 1)}
          {rowNum('desync_udp_fake_ttl', tr('TTL подставного UDP-пакета', 'Fake UDP packet TTL'), 64, undefined, undefined, 1)}
          {isCustom && rowNum('desync_udplen', tr('Дополнение длины UDP (байт)', 'UDP length padding (bytes)'), 1472)}
          {rowTxt('desync_udp_fake_payload', tr('Полезная нагрузка UDP (HEX)', 'UDP fake payload (HEX)'), '0xc000... / file:.bin', 'mono')}
          {rowTxt('desync_udp_out_range', tr('Диапазон исходящих UDP-пакетов', 'Outbound UDP packet range'), 'a1-4', 'mono')}
        </>
      )}
      <FormRow label={tr('Удерживать UDP-сокет', 'Keep UDP socket')} desc={getFieldDesc('desync_udp_keep_socket')}>
        <Select
          value={normalizeKeepSocket(draft.desync_udp_keep_socket)}
          onChange={(val) => patch({ desync_udp_keep_socket: val })}
          options={[
            { value: '', label: tr('По умолчанию', 'Default') },
            { value: '1', label: tr('Включено', 'Enabled') },
            { value: '0', label: tr('Выключено', 'Disabled') },
          ]}
        />
      </FormRow>
      <div class="ty-form-row">
        <ClientHelloPreview
          mode={asString(draft.desync_mode, 'fake_split')}
          splitPos={asString(draft.desync_split_pos, 'midsld')}
          seqovl={asNumber(draft.desync_seqovl, 0)}
          tlsrecFirst={asBool(draft.desync_tlsrec_first, false)}
        />
        {/* @tachyon-full-only:start */}
        <div style={{ marginTop: '6px' }}>
          <button
            type="button"
            class="btn btn-sm"
            {...(fuzzerBtnAttr ? { 'data-section-open-fuzzer': '' } : {})}
            onClick={() => openStrategyFuzzerModal()}
          >
            {tr('Открыть Strategy Fuzzer', 'Open Strategy Fuzzer')}
          </button>
        </div>
        <details
          data-desync-domains-panel
          style={{ marginTop: '8px', border: '1px solid var(--border)', borderRadius: 'var(--r-btn)', padding: '6px 10px' }}
          onToggle={(e) => setDomOpen((e.currentTarget as HTMLDetailsElement).open)}
        >
          <summary style={{ cursor: 'pointer', fontSize: '12px', fontWeight: 500 }}>
            {tr('Обученные стратегии по доменам (Adaptive Desync)', 'Per-Domain Learned Strategies (Adaptive Desync)')}
          </summary>
          {domOpen && (
            <div class="ty-stack" style={{ gap: '6px', marginTop: '8px' }}>
              <div class="ty-row" style={{ gap: '6px', flexWrap: 'wrap' }}>
                {domClass && <span class="tachyon-studio-chip mono">{tr('Профиль:', 'Profile:')} {domClass}</span>}
                <input
                  type="text"
                  class="ty-input"
                  style={{ flex: '1 1 140px' }}
                  placeholder={tr('Фильтр по домену…', 'Filter by domain…')}
                  value={domQuery}
                  onInput={(e) => setDomQuery((e.currentTarget as HTMLInputElement).value)}
                />
                <button type="button" class="btn btn-sm" disabled={domLoading} onClick={() => void loadDesyncDomains()}>
                  {tr('Обновить', 'Refresh')}
                </button>
                <button type="button" class="btn btn-sm btn-danger" disabled={domLoading} onClick={() => void resetDesyncDomain()}>
                  {tr('Сбросить всё', 'Reset All')}
                </button>
              </div>
              {(() => {
                const q = domQuery.trim().toLowerCase();
                const list = q ? domRows.filter((d) => d.host.toLowerCase().includes(q)) : domRows;
                if (domLoading) return <span class="ty-muted" style={{ fontSize: '12px' }}>{tr('Загрузка…', 'Loading…')}</span>;
                if (!list.length) {
                  return <span class="ty-muted" style={{ fontSize: '12px' }}>{tr('Нет активных привязок стратегий к доменам.', 'No learned per-domain strategies recorded yet.')}</span>;
                }
                return (
                  <div style={{ maxHeight: '200px', overflowY: 'auto' }}>
                    <table class="tachyon-studio-server-table ty-tabnum">
                      <thead>
                        <tr>
                          <th>{tr('Домен', 'Domain')}</th>
                          <th>{tr('Уровень', 'Tier')}</th>
                          <th>{tr('Стратегия', 'Strategy')}</th>
                          <th>{tr('Статус', 'Status')}</th>
                          <th />
                        </tr>
                      </thead>
                      <tbody>
                        {list.map((item) => (
                          <tr key={item.host}>
                            <td class="mono">{item.host}</td>
                            <td>L{item.tier}</td>
                            <td class="mono">{item.recipe_label || item.mode || '—'}</td>
                            <td>{item.verified_32k ? tr('Подтверждено (32 КБ)', 'Verified (32 KB)') : `${tr('Отказы', 'Fails')}: ${item.consecutive_fails}`}</td>
                            <td>
                              <button type="button" class="btn btn-sm btn-danger" onClick={() => void resetDesyncDomain(item.host)}>
                                {tr('Сбросить', 'Reset')}
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                );
              })()}
            </div>
          )}
        </details>
        {/* @tachyon-full-only:end */}
      </div>
    </>
  );
}
