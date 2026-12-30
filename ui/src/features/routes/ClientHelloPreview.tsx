import { tr } from '../../i18n';

export interface ClientHelloPreviewProps {
  mode?: string;
  splitPos?: string;
  seqovl?: number;
  tlsrecFirst?: boolean;
  sampleHost?: string;
}

export function resolveSplitOffsets(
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
    else if (tok === 'endhost-1') offsets.push(Math.max(sniStart + 1, sniEnd - 1));
    else if (tok === 'extlen') offsets.push(Math.max(8, sniStart - 6));
    else {
      const n = Number.parseInt(tok, 10);
      if (Number.isFinite(n) && n > 0) offsets.push(n);
    }
  }
  return Array.from(new Set(offsets)).sort((a, b) => a - b);
}

export function ClientHelloPreview({
  mode = 'fake_split',
  splitPos = 'midsld',
  seqovl = 0,
  tlsrecFirst = false,
  sampleHost = 'www.youtube.com',
}: ClientHelloPreviewProps) {
  const effMode = mode.trim() || 'fake_split';
  const effSplit = splitPos.trim() || 'midsld';
  const host = sampleHost.trim() || 'www.youtube.com';

  const tlsHdrLen = 5;
  const hsHdrLen = 40;
  const sniStart = tlsHdrLen + hsHdrLen;
  const sniEnd = sniStart + host.length;
  const totalBytes = sniEnd + 16;

  const cuts = resolveSplitOffsets(effSplit, sniStart, sniEnd).filter(
    (c) => c > 0 && c < totalBytes,
  );
  const boundaries = [0, ...cuts, totalBytes];
  const segments = boundaries.slice(0, -1).map((start, idx) => ({
    index: idx + 1,
    start,
    end: boundaries[idx + 1],
    len: boundaries[idx + 1] - start,
  }));

  const isDisorder = effMode.includes('disorder');
  const ordered = isDisorder ? [...segments].reverse() : segments;

  const metaParts = [
    `${tr('Режим', 'Mode')}: ${effMode}`,
    `${tr('Разрезы', 'Splits')}: ${cuts.length ? cuts.map((c) => `${c} ${tr('Б', 'B')}`).join(', ') : '—'}`,
  ];
  if (tlsrecFirst) metaParts.push(tr('Нарезка TLS-записи', 'TLS Record Split'));
  if (seqovl > 0) metaParts.push(`seqovl=${seqovl}${tr('Б', 'B')}`);

  return (
    <div
      data-clienthello-preview
      style={{
        display: 'flex',
        flexDirection: 'column',
        gap: '8px',
        padding: '10px 12px',
        borderRadius: 'var(--r-btn)',
        border: '1px solid var(--border)',
        background: 'var(--bg)',
      }}
    >
      <div
        style={{
          display: 'flex',
          justifyContent: 'space-between',
          alignItems: 'center',
          flexWrap: 'wrap',
          gap: '6px',
          fontSize: '12px',
        }}
      >
        <strong style={{ color: 'var(--text)' }}>
          {tr(`Схема нарезки ClientHello (${host})`, `ClientHello Slice Layout (${host})`)}
        </strong>
        <span class="ty-muted" style={{ fontSize: '11px' }}>
          {metaParts.join(' · ')}
        </span>
      </div>

      <div class="ty-split-preview" style={{ padding: '6px', gap: '6px' }}>
        {ordered.map((seg, i) => {
          const pct = Math.max(10, Math.round((seg.len / totalBytes) * 100));
          const coversSni = seg.start < sniEnd && seg.end > sniStart;
          return (
            <div
              key={`${seg.index}-${seg.start}`}
              class={coversSni ? 'ty-split-preview__chunk' : undefined}
              style={{
                flex: `${pct} 1 0`,
                minWidth: '88px',
                padding: '6px 8px',
                borderRadius: '5px',
                border: coversSni ? '1px solid var(--accent-ring)' : '1px solid var(--border)',
                background: coversSni ? 'var(--accent-soft)' : 'var(--surface)',
                color: coversSni ? 'var(--accent-text)' : 'var(--text2)',
                fontSize: '11px',
                lineHeight: 1.35,
                fontVariantNumeric: 'tabular-nums',
              }}
              title={tr(
                `Сегмент #${seg.index}: байты ${seg.start}..${seg.end} (${seg.len} Б)`,
                `Segment #${seg.index}: bytes ${seg.start}..${seg.end} (${seg.len} B)`,
              )}
            >
              <div style={{ fontWeight: 600 }}>
                {`#${seg.index} [${seg.start}..${seg.end}]`}
              </div>
              <div style={{ opacity: 0.82 }}>
                {`${seg.len} ${tr('Б', 'B')}${isDisorder && i === 0 ? tr(' · обратный порядок', ' · out-of-order') : ''}`}
              </div>
            </div>
          );
        })}
      </div>

      <div class="ty-muted" style={{ fontSize: '11px' }}>
        {tr(
          `SNI занимает байты ${sniStart}..${sniEnd}; всего сегментов: ${segments.length}.`,
          `SNI occupies bytes ${sniStart}..${sniEnd}; total segments: ${segments.length}.`,
        )}
      </div>
    </div>
  );
}
