import type { JsonRecord } from '../../api/types';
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
const DESYNC_UDP_RE = /^(auto|custom|discord)$/;
const SPLIT_POS_PRESETS = 'midsld sni sniext+1 host+1 midsld-2 midsld+2 endhost-1 extlen 1 2 1,midsld 1,sniext+1'.split(' ');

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
  const sniListId = `ty-fake-sni-${ttlKey}`;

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
  const rowNum = (k: string, lbl: string, max: number, ph?: string, df?: string) => (
    <FormRow key={k} label={lbl} desc={getFieldDesc(k)}>
      <input
        type="number"
        min={0}
        max={max}
        class="ty-input ty-tabnum"
        data-field={df}
        value={asNumber(draft[k], 0) || ''}
        placeholder={ph}
        onInput={(e) => patch({ [k]: Number((e.currentTarget as HTMLInputElement).value) || 0 })}
      />
    </FormRow>
  );
  const rowSw = (k: string, lbl: string, def = false) => (
    <SwitchRow key={k} label={lbl} desc={getFieldDesc(k)} checked={asBool(draft[k], def)} onChange={(next) => patch({ [k]: next })} />
  );

  const numRows: Array<[string, string, string, number, boolean]> = [
    [ttlKey, tr('TTL подставного пакета', 'Fake packet TTL'), '4', 64, DESYNC_FAKE_RE.test(preset)],
    ['desync_repeats', tr('Повторы подставного пакета', 'Fake packet repeats'), '2', 20, DESYNC_FAKE_RE.test(preset)],
    ['desync_split_delay_ms', tr('Задержка между фрагментами (мс)', 'Split delay (ms)'), '2', 500, preset === 'auto' || isCustom],
    ['desync_seqovl', tr('Перекрытие SEQ (байт)', 'SEQ overlap (bytes)'), '0', 1400, isCustom],
    ['desync_wsize', tr('Размер окна TCP', 'TCP window size'), '', 65535, isCustom],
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
          <input type="text" class="ty-input" list={`${sniListId}-sp`} data-field="desync_split_pos" value={asString(draft.desync_split_pos, 'midsld')} placeholder="midsld" onInput={(e) => patch({ desync_split_pos: (e.currentTarget as HTMLInputElement).value })} />
          <datalist id={`${sniListId}-sp`}>{SPLIT_POS_PRESETS.map((p) => <option key={p} value={p} />)}</datalist>
        </FormRow>
      )}
      {DESYNC_FAKE_RE.test(preset) && (
        <FormRow label={tr('SNI подставного пакета', 'Fake packet SNI')} desc={getFieldDesc('desync_fake_sni')}>
          <input type="text" class="ty-input" list={sniListId} value={asString(draft.desync_fake_sni)} placeholder="ya.ru" onInput={(e) => patch({ desync_fake_sni: (e.currentTarget as HTMLInputElement).value })} />
          <datalist id={sniListId}>
            {FAKE_SNI_SUGGESTIONS.map((sni) => <option key={sni} value={sni} />)}
          </datalist>
        </FormRow>
      )}
      {isCustom && (
        <FormRow label={tr('Пул SNI для ротации', 'SNI rotation pool')} desc={getFieldDesc('desync_sni_pool')}>
          <DynamicList values={parseStringList(draft.desync_sni_pool)} placeholder="ya.ru" onChange={(next) => patch({ desync_sni_pool: next })} />
        </FormRow>
      )}
      {numRows.filter(([, , , , show]) => show).map(([k, label, ph, max]) => rowNum(k, label, max, ph, k))}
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
      {udpFakeOn && (
        <>
          {DESYNC_UDP_RE.test(preset) && (
            <>
              {rowNum('desync_udp_repeats', tr('Повторы UDP-пакета', 'UDP packet repeats'), 20)}
              {rowNum('desync_udp_fake_ttl', tr('TTL подставного UDP-пакета', 'Fake UDP packet TTL'), 64)}
            </>
          )}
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
        {/* @tachyon-full-only:end */}
      </div>
    </>
  );
}
