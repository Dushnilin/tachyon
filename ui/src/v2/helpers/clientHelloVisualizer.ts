// @ts-nocheck
/* eslint-disable */
import { tr } from '../tachyon/helpers/i18n';

export interface ClientHelloVisualizerOptions {
  mode?: string;
  splitPos?: string;
  seqovl?: number;
  tlsrecFirst?: boolean;
  sampleHost?: string;
}

function resolveSplitOffsets(
  splitSpec: string,
  sniStart: number,
  sniEnd: number,
): number[] {
  const tokens = splitSpec
    .split(',')
    .map((t) => t.trim().toLowerCase())
    .filter(Boolean);
  const sniLen = Math.max(1, sniEnd - sniStart);
  const midsld = sniStart + Math.floor(sniLen / 2);
  const offsets: number[] = [];

  for (const tok of tokens.length ? tokens : ['midsld']) {
    if (tok === 'sni') offsets.push(sniStart);
    else if (tok === 'sniext+1') offsets.push(Math.max(6, sniStart - 2));
    else if (tok === 'host+1') offsets.push(sniStart + 1);
    else if (tok === 'midsld-2') offsets.push(Math.max(sniStart, midsld - 2));
    else if (tok === 'midsld+2') offsets.push(Math.min(sniEnd, midsld + 2));
    else if (tok === 'midsld') offsets.push(midsld);
    else if (tok === 'endhost-1')
      offsets.push(Math.max(sniStart + 1, sniEnd - 1));
    else if (tok === 'extlen') offsets.push(Math.max(8, sniStart - 6));
    else {
      const n = Number.parseInt(tok, 10);
      if (Number.isFinite(n) && n > 0) {
        offsets.push(n);
      }
    }
  }
  return Array.from(new Set(offsets)).sort((a, b) => a - b);
}

export function renderClientHelloSliceVisualizer(
  opts: ClientHelloVisualizerOptions,
): HTMLElement {
  const mode = (opts.mode || 'fake_split').trim() || 'fake_split';
  const splitSpec = (opts.splitPos || 'midsld').trim() || 'midsld';
  const seqovl = Number(opts.seqovl || 0);
  const tlsrecFirst = Boolean(opts.tlsrecFirst);
  const host = (opts.sampleHost || 'www.youtube.com').trim();

  const tlsHdrLen = 5;
  const hsHdrLen = 40;
  const sniStart = tlsHdrLen + hsHdrLen;
  const sniEnd = sniStart + host.length;
  const totalBytes = sniEnd + 16;

  const cuts = resolveSplitOffsets(splitSpec, sniStart, sniEnd).filter(
    (c) => c > 0 && c < totalBytes,
  );

  const boundaries = [0, ...cuts, totalBytes];
  const segments = boundaries.slice(0, -1).map((start, idx) => ({
    index: idx + 1,
    start,
    end: boundaries[idx + 1],
    len: boundaries[idx + 1] - start,
  }));

  const isDisorder = mode.includes('disorder');
  const displaySegments = isDisorder ? [...segments].reverse() : segments;

  const barChildren: HTMLElement[] = displaySegments.map((seg, i) => {
    const pct = Math.max(8, Math.round((seg.len / totalBytes) * 100));
    const coversSni = seg.start < sniEnd && seg.end > sniStart;
    const bg = coversSni
      ? 'rgba(59, 130, 246, 0.22)'
      : 'rgba(148, 163, 184, 0.16)';
    const border = coversSni
      ? '1px solid rgba(59, 130, 246, 0.55)'
      : '1px solid rgba(148, 163, 184, 0.35)';
    return E(
      'div',
      {
        style: `flex: ${pct} 1 0; min-width: 58px; padding: 6px 8px; border-radius: 5px; background: ${bg}; border: ${border}; font-size: 11px; font-family: monospace; line-height: 1.35;`,
        title: tr(
          `Сегмент #${seg.index}: байты ${seg.start}..${seg.end} (${seg.len} Б)`,
          `Segment #${seg.index}: bytes ${seg.start}..${seg.end} (${seg.len} B)`,
        ),
      },
      [
        E(
          'div',
          { style: 'font-weight: 600;' },
          `#${seg.index} [${seg.start}..${seg.end}]`,
        ),
        E(
          'div',
          { style: 'opacity: 0.78;' },
          `${seg.len} ${tr('Б', 'B')}${isDisorder && i === 0 ? tr(' · обратный порядок', ' · out-of-order') : ''}`,
        ),
      ],
    );
  });

  const badges: string[] = [
    `${tr('Режим', 'Mode')}: ${mode}`,
    `${tr('Разрезы', 'Splits')}: ${cuts.length ? cuts.map((c) => `${c}B`).join(', ') : '—'}`,
  ];
  if (tlsrecFirst) badges.push(tr('Нарезка TLS-записи', 'TLS Record Split'));
  if (seqovl > 0) badges.push(`seqovl=${seqovl}B`);

  return E(
    'div',
    {
      class: 'tachyon-clienthello-visualizer',
      style:
        'border: 1px solid var(--tachyon-border-subtle, rgba(128,128,128,0.25)); border-radius: 8px; padding: 10px 12px; background: var(--tachyon-surface-elevated, rgba(128,128,128,0.05)); display: flex; flex-direction: column; gap: 8px;',
    },
    [
      E(
        'div',
        {
          style:
            'display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 6px; font-size: 12px;',
        },
        [
          E(
            'strong',
            {},
            tr(
              `Схема нарезки ClientHello (${host})`,
              `ClientHello Slice Layout (${host})`,
            ),
          ),
          E(
            'span',
            { style: 'opacity: 0.75; font-size: 11px;' },
            badges.join(' · '),
          ),
        ],
      ),
      E(
        'div',
        {
          style:
            'display: flex; gap: 6px; flex-wrap: wrap; align-items: stretch;',
        },
        barChildren,
      ),
      E(
        'div',
        { style: 'font-size: 11px; opacity: 0.72;' },
        tr(
          `SNI занимает байты ${sniStart}..${sniEnd}; всего сегментов: ${segments.length}.`,
          `SNI occupies bytes ${sniStart}..${sniEnd}; total segments: ${segments.length}.`,
        ),
      ),
    ],
  );
}
