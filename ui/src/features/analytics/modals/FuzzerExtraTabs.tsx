/* @tachyon-full-only:start */
import { useEffect, useState } from 'preact/hooks';
import { endpoints } from '../../../api/endpoints';
import {
  IconClose,
  IconPlus,
  IconRefresh,
  IconSparkles,
  IconTrash,
  IconWrench,
} from '../../../components/Icons';
import { tr } from '../../../i18n';
import { showToast } from '../../../store/toastStore';
import { asArray, asBool, asNumber, asRecord, asString, extractErrorMessage } from '../helpers';
import {
  DEFAULT_DESYNC_PATTERNS,
  type FuzzerPatternsConfig,
} from './fuzzerTypes';

function ChipEditor({
  label,
  values,
  onAdd,
  onRemove,
}: {
  label: string;
  values: Array<string | number | boolean>;
  onAdd: (val: string) => void;
  onRemove: (idx: number) => void;
}) {
  const [draft, setDraft] = useState('');
  const commit = () => {
    const trimmed = draft.trim();
    if (!trimmed) return;
    onAdd(trimmed);
    setDraft('');
  };
  return (
    <div class="ty-fuzzer-field">
      <span class="ty-fuzzer-label">{label}</span>
      <div style={{ display: 'flex', flexWrap: 'wrap', gap: '5px', alignItems: 'center' }}>
        {values.map((val, idx) => (
          <span key={`${String(val)}-${idx}`} class="ty-fuzzer-chip">
            <span class="mono">{String(val)}</span>
            <button
              type="button"
              class="ty-btn-icon"
              style={{ padding: 0, width: '14px', height: '14px', border: 'none', background: 'transparent', cursor: 'pointer', color: 'var(--text2)' }}
              aria-label={`${tr('Удалить', 'Remove')} ${String(val)}`}
              onClick={() => onRemove(idx)}
            >
              <IconClose size={11} />
            </button>
          </span>
        ))}
        <input
          type="text"
          class="ty-input mono"
          style={{ width: '110px', padding: '2px 6px', fontSize: '11.5px' }}
          placeholder="+"
          value={draft}
          onInput={(e) => setDraft((e.currentTarget as HTMLInputElement).value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              commit();
            }
          }}
        />
        <button type="button" class="btn btn-sm" style={{ padding: '2px 7px' }} onClick={commit}>
          <IconPlus size={12} />
        </button>
      </div>
    </div>
  );
}

export function FuzzerPatternsTab({
  patterns,
  onChange,
}: {
  patterns: FuzzerPatternsConfig;
  onChange: (next: FuzzerPatternsConfig) => void;
}) {
  const [saving, setSaving] = useState(false);
  const ds = patterns.desync ?? DEFAULT_DESYNC_PATTERNS;

  const updateDesync = (patch: Partial<FuzzerPatternsConfig['desync']>) => {
    onChange({ ...patterns, desync: { ...ds, ...patch } });
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      const res = asRecord(await endpoints.fuzzer.savePatterns({ ...patterns }));
      if (res.success === false || res.ok === false) {
        throw new Error(asString(res.error, tr('Ошибка сохранения паттернов', 'Failed to save patterns')));
      }
      showToast(tr('Паттерны сохранены', 'Patterns saved successfully!'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка сохранения паттернов', 'Failed to save patterns')), 'error');
    } finally {
      setSaving(false);
    }
  };

  const handleReset = async () => {
    setSaving(true);
    try {
      const res = asRecord(await endpoints.fuzzer.resetPatterns());
      const nextRaw = asRecord(asRecord(res.patterns).desync);
      onChange({
        ...patterns,
        desync: {
          modes: asArray(nextRaw.modes).length
            ? asArray(nextRaw.modes).map(String)
            : [...DEFAULT_DESYNC_PATTERNS.modes],
          split_poses: asArray(nextRaw.split_poses).length
            ? (asArray(nextRaw.split_poses) as Array<string | number>)
            : [...DEFAULT_DESYNC_PATTERNS.split_poses],
          fake_ttls: asArray(nextRaw.fake_ttls).length
            ? asArray(nextRaw.fake_ttls).map((v) => asNumber(v, 3))
            : [...DEFAULT_DESYNC_PATTERNS.fake_ttls],
          fake_snis: asArray(nextRaw.fake_snis).length
            ? asArray(nextRaw.fake_snis).map(String)
            : [...DEFAULT_DESYNC_PATTERNS.fake_snis],
          repeats: asArray(nextRaw.repeats).length
            ? asArray(nextRaw.repeats).map((v) => asNumber(v, 1))
            : [...DEFAULT_DESYNC_PATTERNS.repeats],
          split_delays: asArray(nextRaw.split_delays).length
            ? asArray(nextRaw.split_delays).map((v) => asNumber(v, 1))
            : [...DEFAULT_DESYNC_PATTERNS.split_delays],
          udp_fakes: asArray(nextRaw.udp_fakes).length
            ? asArray(nextRaw.udp_fakes).map((v) => asBool(v, false))
            : [...DEFAULT_DESYNC_PATTERNS.udp_fakes],
        },
      });
      showToast(tr('Паттерны сброшены по умолчанию', 'Patterns reset to defaults!'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Ошибка сброса паттернов', 'Failed to reset patterns')), 'error');
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="ty-fuzzer-card">
        <div style={{ fontSize: '13px', fontWeight: 600, display: 'flex', alignItems: 'center', gap: '6px' }}>
          <IconWrench size={14} />
          <span>{tr('Матрица параметров десинхронизации (tachyon-core)', 'Native Desync (tachyon-core) Matrix Patterns')}</span>
        </div>
        <ChipEditor
          label="modes (--mode)"
          values={ds.modes}
          onAdd={(v) => updateDesync({ modes: [...ds.modes, v] })}
          onRemove={(i) => updateDesync({ modes: ds.modes.filter((_, idx) => idx !== i) })}
        />
        <ChipEditor
          label="split_poses (--split-pos)"
          values={ds.split_poses}
          onAdd={(v) =>
            updateDesync({
              split_poses: [...ds.split_poses, v === 'midsld' || v === 'sni' ? v : Number(v) || v],
            })
          }
          onRemove={(i) => updateDesync({ split_poses: ds.split_poses.filter((_, idx) => idx !== i) })}
        />
        <ChipEditor
          label="fake_ttls (--fake-ttl)"
          values={ds.fake_ttls}
          onAdd={(v) => updateDesync({ fake_ttls: [...ds.fake_ttls, Number(v) || 3] })}
          onRemove={(i) => updateDesync({ fake_ttls: ds.fake_ttls.filter((_, idx) => idx !== i) })}
        />
        <ChipEditor
          label="fake_snis (--fake-sni)"
          values={ds.fake_snis}
          onAdd={(v) => updateDesync({ fake_snis: [...ds.fake_snis, v] })}
          onRemove={(i) => updateDesync({ fake_snis: ds.fake_snis.filter((_, idx) => idx !== i) })}
        />
        <ChipEditor
          label="repeats (--repeats)"
          values={ds.repeats}
          onAdd={(v) => updateDesync({ repeats: [...ds.repeats, Number(v) || 1] })}
          onRemove={(i) => updateDesync({ repeats: ds.repeats.filter((_, idx) => idx !== i) })}
        />
        <ChipEditor
          label="split_delays (--split-delay)"
          values={ds.split_delays}
          onAdd={(v) => updateDesync({ split_delays: [...ds.split_delays, Number(v) || 1] })}
          onRemove={(i) => updateDesync({ split_delays: ds.split_delays.filter((_, idx) => idx !== i) })}
        />
        <ChipEditor
          label="udp_fakes"
          values={ds.udp_fakes}
          onAdd={(v) => updateDesync({ udp_fakes: [...ds.udp_fakes, v.toLowerCase() === 'true' || v === '1'] })}
          onRemove={(i) => updateDesync({ udp_fakes: ds.udp_fakes.filter((_, idx) => idx !== i) })}
        />
      </div>

      <div style={{ display: 'flex', justifyContent: 'space-between', gap: '8px', flexWrap: 'wrap' }}>
        <button type="button" class="btn btn-primary btn-sm" disabled={saving} onClick={() => void handleSave()}>
          {tr('Сохранить', 'Save')}
        </button>
        <button type="button" class="btn btn-sm" disabled={saving} onClick={() => void handleReset()}>
          {tr('Сбросить по умолчанию', 'Reset to Defaults')}
        </button>
      </div>
    </div>
  );
}

export function FuzzerCustomStrategiesTab({
  patterns,
  onChange,
}: {
  patterns: FuzzerPatternsConfig;
  onChange: (next: FuzzerPatternsConfig) => void;
}) {
  const [name, setName] = useState('');
  const [args, setArgs] = useState('');
  const [busy, setBusy] = useState(false);

  const list = patterns.custom_strategies ?? [];

  const handleAdd = async () => {
    const cleanName = name.trim();
    const cleanArgs = args.trim();
    if (!cleanName || !cleanArgs) {
      showToast(tr('Заполните имя и аргументы стратегии', 'Enter strategy name and arguments'), 'error');
      return;
    }
    const next: FuzzerPatternsConfig = {
      ...patterns,
      custom_strategies: [...list, { name: cleanName, args: cleanArgs, engine: 'desync' }],
    };
    setBusy(true);
    try {
      await endpoints.fuzzer.savePatterns({ ...next });
      onChange(next);
      setName('');
      setArgs('');
      showToast(tr('Стратегия сохранена', 'Strategy added'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось сохранить стратегию', 'Failed to save strategy')), 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (idx: number) => {
    const next: FuzzerPatternsConfig = {
      ...patterns,
      custom_strategies: list.filter((_, i) => i !== idx),
    };
    setBusy(true);
    try {
      await endpoints.fuzzer.savePatterns({ ...next });
      onChange(next);
      showToast(tr('Стратегия удалена', 'Strategy deleted'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось удалить стратегию', 'Failed to delete strategy')), 'error');
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '12px' }}>
      <div class="ty-fuzzer-card">
        <b style={{ fontSize: '12.5px' }}>{tr('Добавить пользовательскую стратегию', 'Add Custom Strategy')}</b>
        <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
          <input
            type="text"
            class="ty-input"
            style={{ flex: '1 1 160px' }}
            placeholder={tr('Имя', 'Name')}
            value={name}
            onInput={(e) => setName((e.currentTarget as HTMLInputElement).value)}
          />
          <input
            type="text"
            class="ty-input mono"
            style={{ flex: '2 1 240px' }}
            placeholder="--mode=fake_split --split-pos=midsld --fake-ttl=4"
            value={args}
            onInput={(e) => setArgs((e.currentTarget as HTMLInputElement).value)}
          />
          <button type="button" class="btn btn-primary btn-sm" disabled={busy} onClick={() => void handleAdd()}>
            <IconPlus size={13} />
            {tr('+ Добавить', '+ Add')}
          </button>
        </div>
      </div>

      <div class="ty-bench-table-wrap">
        <table class="ty-table">
          <thead>
            <tr>
              <th>{tr('Имя', 'Name')}</th>
              <th>{tr('Аргументы', 'Arguments')}</th>
              <th style={{ width: '90px', textAlign: 'right' }}>{tr('Действие', 'Action')}</th>
            </tr>
          </thead>
          <tbody>
            {list.length === 0 ? (
              <tr>
                <td colSpan={3} class="ty-muted" style={{ textAlign: 'center', padding: '18px' }}>
                  {tr('Пользовательские стратегии ещё не добавлены.', 'No custom strategies added yet.')}
                </td>
              </tr>
            ) : (
              list.map((item, idx) => (
                <tr key={`${item.name}-${idx}`}>
                  <td style={{ fontWeight: 600 }}>{item.name}</td>
                  <td class="mono" style={{ fontSize: '11.5px', wordBreak: 'break-all' }}>
                    {item.args}
                  </td>
                  <td style={{ textAlign: 'right' }}>
                    <button
                      type="button"
                      class="btn btn-danger btn-sm"
                      disabled={busy}
                      onClick={() => void handleDelete(idx)}
                      aria-label={`${tr('Удалить', 'Delete')} ${item.name}`}
                    >
                      <IconTrash size={12} />
                    </button>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function FuzzerAiRagTab({
  onSynthesize,
  busy,
  analysis,
}: {
  onSynthesize: (prompt: string) => Promise<void>;
  busy: boolean;
  analysis: string;
}) {
  const [prompt, setPrompt] = useState('');
  return (
    <div class="ty-fuzzer-card">
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', flexWrap: 'wrap', gap: '6px' }}>
        <b style={{ display: 'inline-flex', alignItems: 'center', gap: '6px', fontSize: '13px' }}>
          <IconSparkles size={15} />
          <span>{tr('Синтез стратегий с ИИ', 'AI Strategy Synthesizer')}</span>
        </b>
        <span class="ty-muted" style={{ fontSize: '11px' }}>
          {tr('RAG-база знаний + контекст анализа маршрута', 'RAG Knowledge Base + Live Route Probe Context')}
        </span>
      </div>
      <div class="ty-muted" style={{ fontSize: '12px' }}>
        {tr(
          'Оценивает поведение транзитных узлов для выбранной цели и формирует 3–5 профилей десинхронизации для автоматической проверки во вкладке «Бенчмарк и тест».',
          'Evaluates transit network filtering behavior for the selected target and synthesizes 3-5 desync profiles to benchmark automatically.',
        )}
      </div>
      <div style={{ display: 'flex', gap: '8px', flexWrap: 'wrap' }}>
        <input
          type="text"
          class="ty-input"
          style={{ flex: '1 1 240px' }}
          placeholder={tr(
            'Дополнительный контекст (например: буферизация YouTube 4K)...',
            'Additional context (e.g. YouTube 4K buffering)...',
          )}
          value={prompt}
          onInput={(e) => setPrompt((e.currentTarget as HTMLInputElement).value)}
        />
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={busy}
          onClick={() => void onSynthesize(prompt)}
        >
          <IconSparkles size={13} />
          {busy
            ? tr('Синтез...', 'Synthesizing...')
            : tr('Синтезировать с ИИ', 'Synthesize with AI')}
        </button>
      </div>
      {analysis && (
        <div class="ty-dns-rec-card" style={{ borderColor: 'var(--border)' }}>
          <div style={{ fontWeight: 600, fontSize: '12px', marginBottom: '4px' }}>
            {tr('Обоснование ИИ', 'AI Diagnostics & Strategy Rationale')}
          </div>
          <div style={{ fontSize: '12px', whiteSpace: 'pre-wrap' }}>{analysis}</div>
        </div>
      )}
    </div>
  );
}

interface FuzzerHistoryEntry {
  timestamp: number;
  target: string;
  filterType: string;
  bestStrategy: string;
  score: number;
  working: string;
}

export function FuzzerHistoryTab() {
  const [entries, setEntries] = useState<FuzzerHistoryEntry[]>([]);
  const [loading, setLoading] = useState(false);

  const load = async () => {
    setLoading(true);
    try {
      const data = asRecord(await endpoints.fuzzer.history());
      const raw = asArray(data.entries ?? data.history).map((item) => {
        const e = asRecord(item);
        const diag = asRecord(e.filter_diagnosis);
        const det = asRecord(e.dpi_detection);
        const best = asRecord(e.best_strategy);
        const diagLabel = asString(
          diag.class_label,
          asString(diag.filter_class, asString(diag.transport_class)),
        );
        const detType = asString(det.type);
        const detConf = asNumber(det.confidence, 0);
        const filterType =
          diagLabel || (detType ? `${detType}${detConf ? ` (${detConf}%)` : ''}` : '—');
        return {
          timestamp: asNumber(e.timestamp, 0),
          target: asString(e.target, '—'),
          filterType,
          bestStrategy: asString(best.name, asString(e.best_name, '—')),
          score: asNumber(best.score, asNumber(e.score, 0)),
          working: `${asNumber(e.working_count, 0)}/${asNumber(e.total_tested, 0)}`,
        };
      });
      setEntries(raw.reverse());
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось загрузить историю', 'Failed to load history')), 'error');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const handleClear = async () => {
    try {
      await endpoints.fuzzer.clearHistory();
      setEntries([]);
      showToast(tr('История очищена', 'History cleared'), 'success');
    } catch (err) {
      showToast(extractErrorMessage(err, tr('Не удалось очистить историю', 'Failed to clear history')), 'error');
    }
  };

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
        <b style={{ fontSize: '13px' }}>{tr('История бенчмарков', 'Benchmark History')}</b>
        <div style={{ display: 'flex', gap: '8px' }}>
          <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void load()}>
            <IconRefresh size={12} />
            {tr('Обновить', 'Refresh')}
          </button>
          <button type="button" class="btn btn-danger btn-sm" onClick={() => void handleClear()}>
            <IconTrash size={12} />
            {tr('Очистить историю', 'Clear History')}
          </button>
        </div>
      </div>

      <div class="ty-bench-table-wrap">
        <table class="ty-table">
          <thead>
            <tr>
              <th>{tr('Дата', 'Date')}</th>
              <th>{tr('Цель', 'Target')}</th>
              <th>{tr('Тип маршрута/фильтра', 'Filter Type')}</th>
              <th>{tr('Лучшая стратегия', 'Best Strategy')}</th>
              <th style={{ width: '70px' }}>{tr('Оценка', 'Score')}</th>
              <th style={{ width: '80px' }}>{tr('Рабочих', 'Working')}</th>
            </tr>
          </thead>
          <tbody>
            {entries.length === 0 ? (
              <tr>
                <td colSpan={6} class="ty-muted" style={{ textAlign: 'center', padding: '18px' }}>
                  {tr('История бенчмарков пока пуста.', 'No benchmark history yet.')}
                </td>
              </tr>
            ) : (
              entries.map((entry, idx) => (
                <tr key={`${entry.timestamp}-${idx}`}>
                  <td class="ty-tabnum" style={{ fontSize: '11.5px', whiteSpace: 'nowrap' }}>
                    {entry.timestamp > 0 ? new Date(entry.timestamp * 1000).toLocaleString() : '—'}
                  </td>
                  <td>{entry.target}</td>
                  <td>{entry.filterType}</td>
                  <td class="mono" style={{ fontSize: '11.5px' }}>
                    {entry.bestStrategy}
                  </td>
                  <td class="ty-tabnum" style={{ fontWeight: 600 }}>
                    {entry.score}
                  </td>
                  <td class="ty-tabnum">{entry.working}</td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function resolveSplitOffsets(spec: string, sniStart: number, sniEnd: number): number[] {
  const sniLen = Math.max(1, sniEnd - sniStart);
  const midsld = sniStart + Math.floor(sniLen / 2);
  const offsets: number[] = [];
  for (const tok of (spec || 'midsld').split(',').map((t) => t.trim().toLowerCase()).filter(Boolean)) {
    if (tok === 'sni') offsets.push(sniStart);
    else if (tok === 'sniext+1') offsets.push(Math.max(6, sniStart - 2));
    else if (tok === 'host+1') offsets.push(sniStart + 1);
    else if (tok === 'midsld-2') offsets.push(Math.max(sniStart, midsld - 2));
    else if (tok === 'midsld+2') offsets.push(Math.min(sniEnd, midsld + 2));
    else if (tok === 'midsld') offsets.push(midsld);
    else if (tok === 'endhost-1') offsets.push(Math.max(sniStart + 1, sniEnd - 1));
    else if (tok === 'extlen') offsets.push(Math.max(8, sniStart - 6));
    else {
      const n = Number.parseInt(tok, 10);
      if (Number.isFinite(n) && n > 0) offsets.push(n);
    }
  }
  return Array.from(new Set(offsets)).sort((a, b) => a - b);
}

function ClientHelloSliceVisualizer({
  mode,
  splitPos,
  seqovl,
  tlsrec,
  host = 'www.youtube.com',
}: {
  mode: string;
  splitPos: string;
  seqovl: number;
  tlsrec: boolean;
  host?: string;
}) {
  const sniStart = 45;
  const sniEnd = sniStart + host.length;
  const totalBytes = sniEnd + 16;
  const cuts = resolveSplitOffsets(splitPos, sniStart, sniEnd).filter((c) => c > 0 && c < totalBytes);
  const bounds = [0, ...cuts, totalBytes];
  const segments = bounds.slice(0, -1).map((start, idx) => ({
    index: idx + 1,
    start,
    end: bounds[idx + 1],
    len: bounds[idx + 1] - start,
  }));
  const isDisorder = mode.includes('disorder');
  const display = isDisorder ? [...segments].reverse() : segments;

  const badges = [
    `${tr('Режим', 'Mode')}: ${mode}`,
    `split_pos=${splitPos}`,
    `seqovl=${seqovl}B`,
  ];
  if (tlsrec) badges.push('tlsrec');

  return (
    <div class="ty-clienthello-vis">
      <div style={{ display: 'flex', justifyContent: 'space-between', flexWrap: 'wrap', gap: '6px', fontSize: '12px' }}>
        <strong>{tr(`Схема нарезки ClientHello (${host})`, `ClientHello Slice Layout (${host})`)}</strong>
        <span class="ty-muted mono" style={{ fontSize: '11px' }}>
          {badges.join(' · ')}
        </span>
      </div>
      <div class="ty-clienthello-bar">
        {display.map((seg, i) => {
          const coversSni = seg.start < sniEnd && seg.end > sniStart;
          const pct = Math.max(10, Math.round((seg.len / totalBytes) * 100));
          return (
            <div
              key={`${seg.index}-${seg.start}`}
              class={`ty-clienthello-seg${coversSni ? ' is-sni' : ''}`}
              style={{ flex: `${pct} 1 0` }}
            >
              <div style={{ fontWeight: 600 }}>
                #{seg.index} [{seg.start}..{seg.end}]
              </div>
              <div class="ty-muted">
                {seg.len} {tr('Б', 'B')}
                {isDisorder && i === 0 ? tr(' · обратный порядок', ' · out-of-order') : ''}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

interface ScoreboardRow {
  source: string;
  target: string;
  recipe: string;
  wins: number;
  fails: number;
  latencyMs: number;
  healthy: boolean;
}

export function FuzzerScoreboardTab() {
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [vis, setVis] = useState({ mode: 'fake_split', splitPos: 'midsld', seqovl: 0, tlsrec: false });
  const [rows, setRows] = useState<ScoreboardRow[]>([]);

  const load = async () => {
    setLoading(true);
    setError('');
    try {
      const data = asRecord(await endpoints.diagnostics.desyncScoreboard());
      const bestSummary = asRecord(data.fuzzer_summary);
      const bestStrat = asRecord(bestSummary.best_strategy);
      setVis({
        mode: asString(bestStrat.preset, asString(bestStrat.mode, 'fake_split')),
        splitPos: asString(bestStrat.split_pos, 'midsld'),
        seqovl: asNumber(bestStrat.seqovl, 0),
        tlsrec: asBool(bestStrat.tlsrec, false),
      });
      setRows(
        asArray(data.rows).slice(0, 60).map((item) => {
          const r = asRecord(item);
          return {
            source: asString(r.source),
            target: asString(r.target),
            recipe: asString(r.recipe, asString(r.state)),
            wins: asNumber(r.wins, 0),
            fails: asNumber(r.fails, 0),
            latencyMs: asNumber(r.latency_ms, 0),
            healthy: asBool(r.healthy, true),
          };
        }),
      );
    } catch (err) {
      setError(extractErrorMessage(err, tr('Не удалось загрузить L3 Scoreboard', 'Failed to load L3 scoreboard')));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  return (
    <div class="ty-stack" style={{ gap: '10px' }}>
      <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', gap: '8px', flexWrap: 'wrap' }}>
        <b style={{ fontSize: '13px' }}>
          {tr('Адаптивная таблица L3-десинхронизации', 'Adaptive L3 Desync & Address Scoreboard')}
        </b>
        <button type="button" class="btn btn-sm" disabled={loading} onClick={() => void load()}>
          <IconRefresh size={12} />
          {tr('Обновить', 'Refresh')}
        </button>
      </div>

      {error && (
        <div class="badge badge-danger" style={{ whiteSpace: 'normal', padding: '8px 10px' }}>
          {error}
        </div>
      )}

      <ClientHelloSliceVisualizer
        mode={vis.mode}
        splitPos={vis.splitPos}
        seqovl={vis.seqovl}
        tlsrec={vis.tlsrec}
      />

      <div class="ty-bench-table-wrap">
        <table class="ty-table">
          <thead>
            <tr>
              <th>{tr('Источник', 'Source')}</th>
              <th>{tr('Цель', 'Target')}</th>
              <th>{tr('Стратегия / Состояние', 'Strategy / State')}</th>
              <th>{tr('Побед / Сбоев', 'Wins / Fails')}</th>
              <th style={{ textAlign: 'right' }}>{tr('Задержка', 'Latency')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.length === 0 ? (
              <tr>
                <td colSpan={5} class="ty-muted" style={{ textAlign: 'center', padding: '18px' }}>
                  {tr('Активных L3-наблюдений пока нет.', 'No active L3 domain/address observations yet.')}
                </td>
              </tr>
            ) : (
              rows.map((row, idx) => (
                <tr key={`${row.source}-${row.target}-${idx}`}>
                  <td>{row.source}</td>
                  <td class="mono">{row.target}</td>
                  <td>{row.recipe}</td>
                  <td class="ty-tabnum" style={{ color: row.healthy ? 'inherit' : 'var(--danger)' }}>
                    {row.wins} / {row.fails}
                  </td>
                  <td class="ty-tabnum" style={{ textAlign: 'right' }}>
                    {row.latencyMs > 0 ? `${row.latencyMs} ${tr('мс', 'ms')}` : '—'}
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
/* @tachyon-full-only:end */
