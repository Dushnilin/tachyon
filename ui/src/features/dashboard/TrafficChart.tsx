import { useEffect, useRef, useState } from 'preact/hooks';
import { endpoints } from '../../api/endpoints';
import type { JsonRecord } from '../../api/types';
import { createWsStream, type WsStreamState } from '../../api/ws';
import { tr } from '../../i18n';
import { isHolidayActive, openHolidayFeature } from '../../theme/holiday';
import { asNumber, asRecord, prettyBytes, type TrafficHistoryPoint } from './helpers';

export interface TrafficChartProps {
  enabled: boolean;
  viewMode?: string;
  onSample?: (downSpeed: number, upSpeed: number) => void;
}

const MAX_POINTS = 30;

export function TrafficChart({ enabled, viewMode = 'area', onSample }: TrafficChartProps) {
  const [history, setHistory] = useState<TrafficHistoryPoint[]>([]);
  const [currentDown, setCurrentDown] = useState(0);
  const [currentUp, setCurrentUp] = useState(0);
  const [wsState, setWsState] = useState<WsStreamState>('closed');
  const prevTotalsRef = useRef<{ dl: number; ul: number; ts: number } | null>(null);
  const onSampleRef = useRef(onSample);
  onSampleRef.current = onSample;

  useEffect(() => {
    if (!enabled) {
      setWsState('closed');
      return;
    }

    const pushSample = (down: number, up: number) => {
      const safeDown = Math.max(0, down);
      const safeUp = Math.max(0, up);
      setCurrentDown(safeDown);
      setCurrentUp(safeUp);
      setHistory((prev) => [
        ...prev.slice(-(MAX_POINTS - 1)),
        { ts: Date.now(), down: safeDown, up: safeUp },
      ]);
      onSampleRef.current?.(safeDown, safeUp);
    };

    const handleFrame = (frame: JsonRecord) => {
      // Live WS `/api/core/ws/traffic` emits { down, up } bytes/s directly.
      if (typeof frame.down === 'number' || typeof frame.up === 'number') {
        pushSample(asNumber(frame.down, 0), asNumber(frame.up, 0));
        return;
      }
      // Polling fallback from `/api/core/connections` emits cumulative counters under `clash`.
      const clash = asRecord(frame.clash);
      const dlTotal = asNumber(clash.downloadTotal ?? frame.downloadTotal, -1);
      const ulTotal = asNumber(clash.uploadTotal ?? frame.uploadTotal, -1);
      if (dlTotal >= 0 && ulTotal >= 0) {
        const now = Date.now();
        const prev = prevTotalsRef.current;
        prevTotalsRef.current = { dl: dlTotal, ul: ulTotal, ts: now };
        if (prev && now > prev.ts) {
          const dtSec = (now - prev.ts) / 1000;
          pushSample(
            Math.max(0, (dlTotal - prev.dl) / dtSec),
            Math.max(0, (ulTotal - prev.ul) / dtSec),
          );
        }
      }
    };

    const stream = createWsStream<JsonRecord>('/api/core/ws/traffic', {
      onMessage: handleFrame,
      onStateChange: setWsState,
      fallbackPoll: async () => endpoints.core.connections(),
      pollIntervalMs: 2500,
    });
    stream.start();

    return () => {
      stream.stop();
    };
  }, [enabled]);

  const pts =
    history.length >= 2
      ? history
      : [
          { ts: Date.now() - 3000, down: 0, up: 0 },
          { ts: Date.now(), down: currentDown, up: currentUp },
        ];
  const peakDown = Math.max(...pts.map((p) => p.down), currentDown, 0);
  const peakUp = Math.max(...pts.map((p) => p.up), currentUp, 0);
  const maxSpeed = Math.max(peakDown, peakUp, 1024 * 64);

  const w = 600;
  const h = 150;
  const padLeft = 8;
  const padRight = 8;
  const padTop = 12;
  const padBottom = 18;
  const plotW = w - padLeft - padRight;
  const plotH = h - padTop - padBottom;

  const toCoords = (selector: (p: TrafficHistoryPoint) => number) =>
    pts.map((p, idx) => {
      const x = padLeft + (idx / Math.max(pts.length - 1, 1)) * plotW;
      const ratio = Math.min(1, Math.max(0, selector(p) / maxSpeed));
      const y = padTop + plotH - ratio * plotH;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    });

  const downLine = `M ${toCoords((p) => p.down).join(' L ')}`;
  const downArea = `${downLine} L ${padLeft + plotW},${padTop + plotH} L ${padLeft},${padTop + plotH} Z`;
  const upLine = `M ${toCoords((p) => p.up).join(' L ')}`;
  const upArea = `${upLine} L ${padLeft + plotW},${padTop + plotH} L ${padLeft},${padTop + plotH} Z`;

  return (
    <div
      class={`tachyon-traffic-chart-card${
        viewMode === 'dual_telemetry'
          ? ' tachyon-traffic-chart-card--dual-telemetry'
          : viewMode === 'gauges'
            ? ' tachyon-traffic-chart-card--gauges'
            : ''
      }`}
      data-chart-view={viewMode}
      data-ws-state={wsState}
    >
      <div class="tachyon-traffic-chart-card__header">
        <span
          class="tachyon-dual-card__title-text"
          onDblClick={() => {
            if (isHolidayActive()) openHolidayFeature('matrix');
          }}
        >
          {tr('График трафика', 'Traffic Graph')}
        </span>
        <div class="tachyon-traffic-chart-card__legend">
          <span class="tachyon-traffic-chart-card__legend-item">
            <span class="tachyon-traffic-chart-card__dot" style={{ background: '#0a84ff' }} />
            <span data-chart-legend="down" class="tabnum">
              {tr('Входящий', 'Downlink')}: {prettyBytes(currentDown)}/s
            </span>
          </span>
          <span class="tachyon-traffic-chart-card__legend-item">
            <span class="tachyon-traffic-chart-card__dot" style={{ background: '#64d2ff' }} />
            <span data-chart-legend="up" class="tabnum">
              {tr('Исходящий', 'Uplink')}: {prettyBytes(currentUp)}/s
            </span>
          </span>
        </div>
      </div>

      {viewMode === 'dual_telemetry' ? (
        <div class="tachyon-traffic-dual-grid">
          {(
            [
              ['is-down', 'down', `↓ ${tr('ПРИЁМ (RX)', 'DOWNLINK (RX)')}`, currentDown, peakDown, '#0a84ff', (p: TrafficHistoryPoint) => p.down],
              ['is-up', 'up', `↑ ${tr('ОТДАЧА (TX)', 'UPLINK (TX)')}`, currentUp, peakUp, '#64d2ff', (p: TrafficHistoryPoint) => p.up],
            ] as const
          ).map(([dirCls, key, label, cur, peak, color, pick]) => (
            <div key={key} class={`tachyon-traffic-dual-box ${dirCls}`}>
              <div class="tachyon-traffic-dual-box__head">
                <span class={`tachyon-traffic-dual-box__tag ${dirCls}`}>{label}</span>
                <svg viewBox="0 0 120 30" class="tachyon-traffic-dual-box__spark" preserveAspectRatio="none" aria-hidden="true">
                  <path
                    d={`M ${pts.slice(-16).map((p, i, arr) => `${((i / Math.max(arr.length - 1, 1)) * 120).toFixed(1)},${(27 - Math.min(1, pick(p) / maxSpeed) * 24).toFixed(1)}`).join(' L ')}`}
                    fill="none"
                    stroke={color}
                    stroke-width="2"
                    stroke-linecap="round"
                  />
                </svg>
              </div>
              <div class={`tachyon-traffic-dual-box__value ${dirCls} tabnum`} data-chart-val={key}>
                {prettyBytes(cur)}/s
              </div>
              <div class="tachyon-traffic-dual-box__sub tabnum" data-chart-peak={key}>
                {tr('Пик сессии', 'Session peak')}: {prettyBytes(peak)}/s
              </div>
            </div>
          ))}
        </div>
      ) : viewMode === 'gauges' ? (
        <div class="tachyon-traffic-gauges">
          <div class="tachyon-traffic-gauge-box">
            <div class="tachyon-traffic-gauge-box__top">
              <span>↓ {tr('Входящий', 'Downlink')}</span>
              <strong class="tabnum" style={{ color: '#0a84ff' }}>
                {prettyBytes(currentDown)}/s
              </strong>
            </div>
            <div class="progress">
              <div
                class="progress-fill"
                style={{
                  width: `${Math.max(currentDown > 0 ? 4 : 0, Math.min(100, Math.round((currentDown / maxSpeed) * 100)))}%`,
                }}
              />
            </div>
            <div class="ty-muted" style={{ fontSize: '11px' }}>
              {tr('Пик за сессию', 'Session peak')}: {prettyBytes(peakDown)}/s
            </div>
          </div>
          <div class="tachyon-traffic-gauge-box">
            <div class="tachyon-traffic-gauge-box__top">
              <span>↑ {tr('Исходящий', 'Uplink')}</span>
              <strong class="tabnum" style={{ color: '#64d2ff' }}>
                {prettyBytes(currentUp)}/s
              </strong>
            </div>
            <div class="progress">
              <div
                class="progress-fill"
                style={{
                  background: '#64d2ff',
                  width: `${Math.max(currentUp > 0 ? 4 : 0, Math.min(100, Math.round((currentUp / maxSpeed) * 100)))}%`,
                }}
              />
            </div>
            <div class="ty-muted" style={{ fontSize: '11px' }}>
              {tr('Пик за сессию', 'Session peak')}: {prettyBytes(peakUp)}/s
            </div>
          </div>
        </div>
      ) : (
        <div class="tachyon-traffic-chart-card__body">
          <svg
            viewBox={`0 0 ${w} ${h}`}
            class="tachyon-traffic-chart-svg"
            preserveAspectRatio="none"
            aria-label={tr('График трафика', 'Traffic Graph')}
          >
            <defs>
              <linearGradient id="ty-dl-grad" x1="0%" y1="0%" x2="0%" y2="100%">
                <stop offset="0%" stop-color="#0a84ff" stop-opacity="0.32" />
                <stop offset="100%" stop-color="#0a84ff" stop-opacity="0.02" />
              </linearGradient>
              <linearGradient id="ty-ul-grad" x1="0%" y1="0%" x2="0%" y2="100%">
                <stop offset="0%" stop-color="#64d2ff" stop-opacity="0.20" />
                <stop offset="100%" stop-color="#64d2ff" stop-opacity="0.01" />
              </linearGradient>
            </defs>
            {[0.25, 0.5, 0.75, 1].map((frac) => (
              <line
                key={frac}
                x1={padLeft}
                y1={padTop + plotH * frac}
                x2={padLeft + plotW}
                y2={padTop + plotH * frac}
                stroke="var(--border)"
                stroke-width="1"
                stroke-dasharray="3,3"
              />
            ))}
            {viewMode === 'bars' ? (
              pts.slice(-24).map((p, idx) => {
                const slotW = plotW / Math.max(Math.min(pts.length, 24), 1);
                const barW = Math.max(4, Math.min(12, slotW * 0.38));
                const baseX = padLeft + idx * slotW + (slotW - barW * 2 - 2) / 2;
                const dlH = Math.max(2, Math.min(plotH, (p.down / maxSpeed) * plotH));
                const ulH = Math.max(2, Math.min(plotH, (p.up / maxSpeed) * plotH));
                return (
                  <g key={idx}>
                    <rect
                      x={baseX}
                      y={padTop + plotH - dlH}
                      width={barW}
                      height={dlH}
                      rx={2}
                      fill="#0a84ff"
                      opacity={0.92}
                    />
                    <rect
                      x={baseX + barW + 2}
                      y={padTop + plotH - ulH}
                      width={barW}
                      height={ulH}
                      rx={2}
                      fill="#64d2ff"
                      opacity={0.75}
                    />
                  </g>
                );
              })
            ) : (
              <>
                <path d={downArea} fill="url(#ty-dl-grad)" data-chart-dl-area="1" />
                <path
                  d={downLine}
                  fill="none"
                  stroke="#0a84ff"
                  stroke-width="2.4"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  data-chart-dl-line="1"
                />
                <path d={upArea} fill="url(#ty-ul-grad)" data-chart-ul-area="1" />
                <path
                  d={upLine}
                  fill="none"
                  stroke="#64d2ff"
                  stroke-width="2.2"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                  data-chart-ul-line="1"
                />
              </>
            )}
          </svg>
        </div>
      )}
    </div>
  );
}
