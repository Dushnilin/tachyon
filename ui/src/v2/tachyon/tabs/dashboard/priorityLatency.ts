// @ts-nocheck
/* eslint-disable */
// A priority group is a plain selector over the raw server tags, so nothing in
// tachyon-core measures it: latency exists only for servers that belong to
// a URLTest group. That is why the first level showed numbers and every fallback
// node showed N/A, even though the members were reachable all along.
//
// Tachyon's own priority daemon has no such gap - priority.uc probes each member
// through the Clash API on demand, with the group's health URL and check timeout.
// This module does the same for the details modal, so what the user sees is what
// the daemon acts on.

export const PRIORITY_PROBE_TIMEOUT_MS = '2000';

// Measured on a router with a 152-node subscription: asking the core for every
// member's delay at once answered 1 of 152 - the rest came back "Timeout", because
// each request is a real probe through that outbound and they pile up on each
// other. Sequential probing answered 78 of 152, and 4, 8 and 16 at a time all came
// out within noise of sequential (29-33 of the 40 healthiest tags against 32
// sequential), so the cliff is only at "everything at once". Eight keeps the
// modal responsive without paying for that.
export const PRIORITY_PROBE_CONCURRENCY = 8;

export interface PriorityLatencyMember {
  code?: string;
  latency?: number;
}

export interface MeasureOptions {
  healthUrl?: string;
  timeout?: string;
  existing?: Map<string, number>;
  probe: (
    tag: string,
    timeout: string,
    healthUrl: string,
  ) => Promise<{ success: boolean; data?: unknown; error?: string }>;
  /**
   * Called with the reason a node did not answer. The core says what failed -
   * the dial, the tls handshake, the status the server answered with - and
   * "an error occurred in the delay test" on its own tells the user nothing.
   */
  onFailure?: (tag: string, reason: string) => void;
}

/**
 * The reason a probe failed, if the answer carries one.
 *
 * The core answers a failed delay test with the message and the reason
 * beside it. A core that omits the reason answers with the generic message
 * alone, which says nothing about what actually failed and is not passed off
 * as a reason.
 */
export function parseFailureReason(data: unknown, fallback?: string): string {
  const generic = 'an error occurred in the delay test';
  if (data && typeof data === 'object') {
    const reason = (data as { reason?: unknown }).reason;
    if (typeof reason === 'string' && reason.trim()) return reason.trim();
    const message = (data as { message?: unknown }).message;
    if (typeof message === 'string' && message.trim()) {
      const trimmed = message.trim();
      // The generic message is not a reason: it names no cause.
      if (trimmed.toLowerCase() !== generic) return trimmed;
    }
  }
  const rest = (fallback || '').trim();
  return rest.toLowerCase() === generic ? '' : rest;
}

/**
 * Members whose latency is still unknown. A measurement is a positive number:
 * zero is the dashboard's "unknown", and a negative one is "did not answer", so
 * neither is worth keeping. Skipping the negative is what pinned the modal on
 * -1 for the rest of the session after the first bad round.
 */
export function collectUnmeasuredTags(
  members: PriorityLatencyMember[],
  existing?: Map<string, number>,
): string[] {
  const tags: string[] = [];
  const seen = new Set<string>();

  for (const member of members || []) {
    const tag = String(member?.code || '');
    if (!tag || seen.has(tag)) continue;
    if (typeof member?.latency === 'number' && member.latency > 0) continue;
    const cached = existing?.get(tag);
    if (typeof cached === 'number' && cached > 0) continue;
    seen.add(tag);
    tags.push(tag);
  }

  return tags;
}

/**
 * Computes the summary latency for a node across multiple probe URLs according
 * to the configured multi-URL strategy (`best_case`, `best_case_target`,
 * `average`, or default `worst_case`).
 */
export function computeMultiUrlSummaryLatency(
  urlDelays: Record<string, number>,
  urls?: string[],
  strategy?: string,
  fallbackLatency = 0,
): number {
  const cleanUrls = (urls || [])
    .map((u) => String(u || '').trim())
    .filter(Boolean);
  const targetUrls =
    cleanUrls.length > 0 ? cleanUrls : Object.keys(urlDelays || {});

  const measured: number[] = [];
  const positive: number[] = [];
  const failed: number[] = [];
  let primaryDelay: number | null = null;

  for (let i = 0; i < targetUrls.length; i++) {
    const raw = urlDelays ? urlDelays[targetUrls[i]] : undefined;
    if (typeof raw !== 'number' || !Number.isFinite(raw)) {
      continue;
    }
    measured.push(raw);
    if (raw > 0) {
      positive.push(raw);
      if (i === 0) {
        primaryDelay = raw;
      }
    } else {
      failed.push(raw);
    }
  }

  if (measured.length === 0) {
    return fallbackLatency;
  }
  if (positive.length === 0) {
    return -1;
  }

  const key = String(strategy || 'worst_case')
    .trim()
    .toLowerCase();
  if (key === 'best_case') {
    return Math.min(...positive);
  }
  if (key === 'best_case_target') {
    return primaryDelay !== null ? primaryDelay : Math.min(...positive);
  }
  if (key === 'average') {
    return Math.round(positive.reduce((a, b) => a + b, 0) / positive.length);
  }
  if (failed.length > 0) {
    return -1;
  }
  return Math.max(...positive);
}

/**
 * Pulls a delay out of a Clash API delay answer. The endpoint answers either with
 * a single { delay } object or, for a tag that names a group, with a map of members;
 * the fastest member is what the rest of the dashboard shows.
 */
export function parseDelay(data: unknown): number {
  if (!data || typeof data !== 'object') return -1;

  const single = (data as { delay?: unknown }).delay;
  if (typeof single === 'number' && single > 0) return single;

  const delays = Object.values(data as Record<string, unknown>).filter(
    (value): value is number => typeof value === 'number' && value > 0,
  ) as number[];

  return delays.length > 0 ? Math.min(...delays) : -1;
}

/**
 * Measures every member that has no latency yet. Failures resolve to -1 rather
 * than rejecting: one unreachable node must not blank the whole modal, and -1 is
 * what the dashboard already stores for "did not answer".
 */
export async function measurePriorityLatencies(
  members: PriorityLatencyMember[],
  options: MeasureOptions,
): Promise<Map<string, number>> {
  const measured = new Map<string, number>();
  const tags = collectUnmeasuredTags(members, options.existing);
  if (tags.length === 0) return measured;

  const timeout = options.timeout || PRIORITY_PROBE_TIMEOUT_MS;
  const healthUrl = options.healthUrl || '';

  let next = 0;
  const worker = async () => {
    while (next < tags.length) {
      const tag = tags[next++];
      try {
        const response = await options.probe(tag, timeout, healthUrl);
        if (response?.success) {
          measured.set(tag, parseDelay(response.data));
        } else {
          measured.set(tag, -1);
          const reason = parseFailureReason(response?.data, response?.error);
          if (reason && options.onFailure) options.onFailure(tag, reason);
        }
      } catch (error) {
        measured.set(tag, -1);
        const reason = error instanceof Error ? error.message : '';
        if (reason && options.onFailure) options.onFailure(tag, reason);
      }
    }
  };

  const workers = Math.min(PRIORITY_PROBE_CONCURRENCY, tags.length);
  await Promise.all(Array.from({ length: workers }, worker));

  return measured;
}
