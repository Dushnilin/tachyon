// @ts-nocheck
/* eslint-disable */
import { callBaseMethod } from './callBaseMethod';
import { ClashAPI, Tachyon } from '../../types';
import { executeShellCommand } from '../../../helpers';
import { isTransientRpcError } from '../../helpers/isTransientRpcError';

const SUBSCRIPTION_UPDATE_RPC_TIMEOUT_MS = 15000;
const SUBSCRIPTION_UPDATE_POLL_INTERVAL_MS = 1500;
const UI_ACTION_RPC_TIMEOUT_MS = 15000;
const UI_ACTION_TRANSIENT_RPC_GRACE_MS = 30000;
const SERVICE_ACTION_TIMEOUT_MS = 2 * 60 * 1000;
const SERVICE_ACTION_POLL_INTERVAL_MS = 1000;
const LATENCY_TEST_TIMEOUT_MS = 60 * 1000;
const LATENCY_TEST_POLL_INTERVAL_MS = 500;
const COMPONENT_ACTION_RPC_TIMEOUT_MS = 45000;
const COMPONENT_ACTION_LOG_RPC_TIMEOUT_MS = 8000;
const COMPONENT_ACTION_POLL_INTERVAL_MS = 1000;
const COMPONENT_ACTION_SELF_UPDATE_SETTLE_MS = 2000;
const COMPONENT_ACTION_TRANSIENT_RPC_GRACE_MS = 30000;
const COMPONENT_ACTION_MIN_ELAPSED_FOR_SELF_UPDATE_MS = 2000;
const COMPONENT_ACTION_SELF_UPDATE_HARD_TIMEOUT_MS = 120000;
const COMPONENT_ACTION_GENERAL_HARD_TIMEOUT_MS = 15 * 60 * 1000;
const COMPONENT_ACTION_STATE_DIR = '/var/run/tachyon/component-actions';
// Status collection can take several seconds on MIPS routers. A 3s deadline
// discarded healthy responses and left the UI showing its initial stopped state.
const GET_UI_STATE_RPC_TIMEOUT_MS = 15000;

// Read-only Clash snapshots are requested by dashboard, monitoring and the
// inbounds tab from separate timers. Without coalescing, a tab switch or a
// poll boundary that lands on two callers at once runs the same router command
// twice and parses two multi-hundred-KB payloads. Dedupe is in-flight only, so
// the next poll still gets fresh data.
const inflightReads = new Map<string, Promise<unknown>>();

function dedupeRead<T>(key: string, run: () => Promise<T>): Promise<T> {
  const pending = inflightReads.get(key) as Promise<T> | undefined;
  if (pending) return pending;

  const task = Promise.resolve().then(run);
  inflightReads.set(key, task);
  const clear = () => {
    if (inflightReads.get(key) === task) {
      inflightReads.delete(key);
    }
  };
  task.then(clear, clear);
  return task;
}

function sleep(ms: number) {
  return new Promise<void>((resolve) => setTimeout(resolve, ms));
}

function translate(message: string) {
  return typeof _ === 'function' ? _(message) : message;
}

function parseJsonObjectOutput<T>(output: string): T | null {
  if (!output) {
    return null;
  }

  try {
    return JSON.parse(output) as T;
  } catch (_error) {
    const jsonMatch = output.match(/(\{[\s\S]*\})\s*$/);

    if (!jsonMatch) {
      return null;
    }

    try {
      return JSON.parse(jsonMatch[1]) as T;
    } catch (_jsonError) {
      return null;
    }
  }
}

function parseJsonArrayOutput<T>(output: string): T[] | null {
  if (!output) {
    return null;
  }

  try {
    const parsed = JSON.parse(output);
    if (Array.isArray(parsed)) {
      return parsed as T[];
    }
    return null;
  } catch (_error) {
    const jsonMatch = output.match(/(\[[\s\S]*\])\s*$/);

    if (!jsonMatch) {
      return null;
    }

    try {
      const parsed = JSON.parse(jsonMatch[1]);
      return Array.isArray(parsed) ? (parsed as T[]) : null;
    } catch (_jsonError) {
      return null;
    }
  }
}

function parseComponentActionOutput(output: string) {
  return parseJsonObjectOutput<Tachyon.ComponentActionResult>(output);
}

function parseComponentActionResult(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
) {
  return parseComponentActionOutput(response.stdout);
}

function parseComponentActionStartResult(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
) {
  const parsedResponse = parseComponentActionResult(response);

  if (!parsedResponse) {
    return null;
  }

  return parsedResponse as unknown as Tachyon.ComponentActionStartResult;
}

function parseSubscriptionUpdateStartResult(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
) {
  return parseJsonObjectOutput<Tachyon.SubscriptionUpdateStartResult>(
    response.stdout,
  );
}

function parseSubscriptionUpdateJobState(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
) {
  return parseJsonObjectOutput<Tachyon.SubscriptionUpdateJobState>(
    response.stdout,
  );
}

function parseUiActionStartResult(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
) {
  return parseJsonObjectOutput<Tachyon.UiActionStartResult>(response.stdout);
}

function parseServiceActionState(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
) {
  return parseJsonObjectOutput<Tachyon.ServiceActionState>(response.stdout);
}

function parseLatencyActionState(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
) {
  return parseJsonObjectOutput<Tachyon.LatencyActionState>(response.stdout);
}

function isComponentActionJobId(jobId: string) {
  return /^[A-Za-z0-9._-]+$/.test(jobId) && jobId !== '.' && jobId !== '..';
}

async function readComponentActionState(jobId: string) {
  if (!isComponentActionJobId(jobId)) {
    return null;
  }

  try {
    return parseComponentActionOutput(
      await fs.read(`${COMPONENT_ACTION_STATE_DIR}/${jobId}.json`),
    );
  } catch (_error) {
    return null;
  }
}

async function readTachyonVersion() {
  const response = await executeShellCommand({
    command: '/usr/bin/tachyon',
    args: ['show_version'],
    timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
  });

  if ((response.code ?? 0) !== 0 || !response.stdout) {
    return '';
  }

  return response.stdout.trim();
}

async function isComponentActionStillRunning(
  jobId: string,
  component: Tachyon.ComponentName,
  action: Tachyon.ComponentAction,
) {
  const response = await callBaseMethod<Tachyon.UiState>(
    Tachyon.AvailableMethods.GET_UI_STATE,
    [],
    { timeout: GET_UI_STATE_RPC_TIMEOUT_MS },
  );

  return (
    response.success &&
    response.data.actions.component.some(
      (state) =>
        state.job_id === jobId &&
        state.component === component &&
        state.action === action &&
        state.running,
    )
  );
}

function componentActionFailure(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
  parsedResponse?: Pick<Tachyon.ComponentActionResult, 'message'> | null,
) {
  return {
    success: false,
    error: parsedResponse?.message || response.stderr || _('Failed to execute'),
  } as Tachyon.MethodFailureResponse;
}

function uiActionFailure(
  response: Awaited<ReturnType<typeof executeShellCommand>>,
  parsedResponse?: { message?: string } | null,
  fallback: string = _('Failed to execute'),
) {
  return {
    success: false,
    error: parsedResponse?.message || response.stderr || fallback,
  } as Tachyon.MethodFailureResponse;
}

function createTransientRpcGraceTracker(graceMs: number) {
  let failureStartedAt = 0;

  return {
    reset() {
      failureStartedAt = 0;
    },
    shouldContinue(error?: string) {
      if (!isTransientRpcError(error)) {
        failureStartedAt = 0;
        return false;
      }

      if (!failureStartedAt) {
        failureStartedAt = Date.now();
      }

      return Date.now() - failureStartedAt < graceMs;
    },
  };
}

const UI_STATE_DIRS = ['/tmp/tachyon-rs/ui-state', '/var/run/tachyon/ui-state'];

async function readFirstUiStateFile(filename: string): Promise<string> {
  if (typeof fs === 'undefined') {
    return '';
  }
  const fsWithDirect = fs as unknown as {
    read_direct?: (path: string, type?: string) => Promise<string>;
  };
  const readFn =
    typeof fsWithDirect.read_direct === 'function'
      ? (p: string) => fsWithDirect.read_direct!(p, 'text')
      : typeof fs.read === 'function'
        ? (p: string) => fs.read(p)
        : null;
  if (!readFn) {
    return '';
  }
  for (const dir of UI_STATE_DIRS) {
    try {
      const raw = await readFn(`${dir}/${filename}`);
      if (typeof raw === 'string' && raw.trim()) {
        return raw;
      }
    } catch (_error) {
      // Fallback file unavailable in this directory
    }
  }
  return '';
}

const LOG_TAIL_CHARS = 96 * 1024;
const CORE_LOG_PATHS = [
  '/tmp/tachyon-core/tachyon-core.log',
  '/tmp/tachyon-core/tachyon-core.log.prev',
];
const PANEL_LOG_PATHS = [
  '/var/run/tachyon/daemon.log',
  '/tmp/tachyon-rs/daemon.log',
];

async function readLogFilesTail(paths: string[]): Promise<string> {
  if (typeof fs === 'undefined' || typeof fs.read !== 'function') {
    return '';
  }

  const parts: string[] = [];
  for (const path of paths) {
    try {
      const raw = await fs.read(path);
      if (typeof raw === 'string' && raw.trim()) {
        parts.push(`--- ${path} ---\n${raw.slice(-LOG_TAIL_CHARS).trimEnd()}`);
      }
    } catch (_error) {
      // Log rotation removed this file; keep trying the rest.
    }
  }

  return parts.join('\n\n');
}

// Logs are files, not live core RPC: when the panel method fails (core
// stopped, method missing on an older binary, rpcd exec denied) read the
// on-disk files directly so the diagnostics tab can always show something.
async function readLogsFallback(coreOnly: boolean): Promise<string> {
  const parts = [
    await readLogFilesTail(
      coreOnly ? CORE_LOG_PATHS : [...CORE_LOG_PATHS, ...PANEL_LOG_PATHS],
    ),
  ];

  if (!coreOnly) {
    for (const command of ['/sbin/logread', '/usr/sbin/logread']) {
      const response = await executeShellCommand({
        command,
        args: ['-e', 'tachyon', '-l', '500'],
        timeout: 5000,
      });
      if ((response.code ?? 1) === 0 && response.stdout.trim()) {
        parts.push(
          `--- ${command} -e tachyon ---\n${response.stdout.trimEnd()}`,
        );
        break;
      }
    }
  }

  return parts.filter(Boolean).join('\n\n');
}

async function checkLogsWithFileFallback(coreOnly: boolean) {
  const method = coreOnly
    ? Tachyon.AvailableMethods.CHECK_TACHYON_CORE_LOGS
    : Tachyon.AvailableMethods.CHECK_LOGS;
  const response = await callBaseMethod<unknown>(method);

  if (
    response.success &&
    typeof response.data === 'string' &&
    response.data.trim()
  ) {
    return response;
  }

  const fallback = await readLogsFallback(coreOnly);
  if (fallback) {
    return { success: true as const, data: fallback };
  }

  return response;
}

export const TachyonShellMethods = {
  checkDNSAvailable: async () =>
    callBaseMethod<Tachyon.DnsCheckResult>(
      Tachyon.AvailableMethods.CHECK_DNS_AVAILABLE,
    ),
  checkFakeIP: async () =>
    callBaseMethod<Tachyon.FakeIPCheckResult>(
      Tachyon.AvailableMethods.CHECK_FAKEIP,
    ),
  checkNftRules: async () =>
    callBaseMethod<Tachyon.NftRulesCheckResult>(
      Tachyon.AvailableMethods.CHECK_NFT_RULES,
    ),
  checkInboundsConfig: async () =>
    callBaseMethod<Tachyon.InboundsConfigCheckResult>(
      Tachyon.AvailableMethods.CHECK_INBOUNDS_CONFIG,
    ),
  getStatus: async () =>
    callBaseMethod<Tachyon.GetStatus>(Tachyon.AvailableMethods.GET_STATUS),
  getExitCountry: async (opts?: { refresh?: boolean; node?: string }) => {
    const args: string[] = [];
    if (opts?.refresh) {
      args.push('refresh=1');
    }
    if (opts?.node) {
      args.push(`node=${opts.node}`);
    }
    const res = await callBaseMethod<Tachyon.ExitCountryResult>(
      Tachyon.AvailableMethods.GET_EXIT_COUNTRY,
      args,
      { timeout: 10000 },
    );
    if (res.success && res.data && typeof res.data === 'object') {
      return res;
    }
    if (typeof fetch === 'function' && typeof window !== 'undefined') {
      try {
        const params = new URLSearchParams();
        if (opts?.refresh) params.set('refresh', '1');
        if (opts?.node) params.set('node', opts.node);
        const qs = params.toString();
        const url = qs ? `/api/exit-country?${qs}` : '/api/exit-country';
        const httpRes = await fetch(url, { credentials: 'same-origin' });
        if (httpRes.ok) {
          const parsed = (await httpRes.json()) as Tachyon.ExitCountryResult;
          if (parsed && typeof parsed === 'object') {
            return { success: true as const, data: parsed };
          }
        }
      } catch (_err) {
        // Fallback HTTP endpoint unavailable (e.g. OpenWrt LuCI)
      }
    }
    return res;
  },
  getOutboundMetadata: async (section: string) =>
    callBaseMethod<Tachyon.GetOutboundMetadata>(
      Tachyon.AvailableMethods.GET_OUTBOUND_METADATA,
      [section],
    ),
  getSubscriptionMetadata: async (section: string) =>
    callBaseMethod<
      Tachyon.SubscriptionMetadata | Tachyon.SubscriptionMetadata[]
    >(Tachyon.AvailableMethods.GET_SUBSCRIPTION_METADATA, [section]),
  checkTachyonCore: async () =>
    callBaseMethod<Tachyon.TachyonCoreCheckResult>(
      Tachyon.AvailableMethods.CHECK_TACHYON_CORE,
    ),
  checkInbounds: async () =>
    callBaseMethod<Tachyon.InboundsCheckResult>(
      Tachyon.AvailableMethods.CHECK_INBOUNDS,
      [],
      { timeout: 30000 },
    ),
  getTachyonCoreStatus: async () =>
    callBaseMethod<Tachyon.GetTachyonCoreStatus>(
      Tachyon.AvailableMethods.GET_TACHYON_CORE_STATUS,
      [],
      { allowNonZeroWithStdout: true },
    ),
  getEngineStatus: async () =>
    callBaseMethod<Tachyon.GetEngineStatus>(
      Tachyon.AvailableMethods.GET_ENGINE_STATUS,
      [],
      { allowNonZeroWithStdout: true },
    ),
  getTailscalePeers: async () =>
    callBaseMethod<Tachyon.GetTailscalePeers>(
      Tachyon.AvailableMethods.GET_TAILSCALE_PEERS,
      [],
      { allowNonZeroWithStdout: true },
    ),
  getFptnStatus: async () =>
    callBaseMethod<Tachyon.GetFptnStatus>(
      Tachyon.AvailableMethods.GET_FPTN_STATUS,
      [],
      { allowNonZeroWithStdout: true },
    ),
  getClashApiProxies: () =>
    dedupeRead('clash-proxies', async () => {
      const res = await callBaseMethod<ClashAPI.Proxies>(
        Tachyon.AvailableMethods.CLASH_API,
        [Tachyon.AvailableClashAPIMethods.GET_PROXIES],
      );
      if (res.success && res.data?.proxies) {
        return res;
      }
      const raw = await readFirstUiStateFile('clash-proxies.json');
      const parsed = parseJsonObjectOutput<ClashAPI.Proxies>(raw);
      if (
        parsed?.proxies &&
        typeof parsed.proxies === 'object' &&
        !Array.isArray(parsed.proxies)
      ) {
        return {
          success: true as const,
          data: { ...parsed, tachyon_cached: true },
        };
      }
      return res;
    }),
  getClashApiConnections: () =>
    dedupeRead('clash-connections', async () => {
      const res = await callBaseMethod<unknown>(
        Tachyon.AvailableMethods.CLASH_API,
        [Tachyon.AvailableClashAPIMethods.GET_CONNECTIONS],
      );
      if (
        res.success &&
        res.data &&
        typeof res.data === 'object' &&
        Array.isArray((res.data as { connections?: unknown }).connections)
      ) {
        return res;
      }
      const raw = await readFirstUiStateFile('clash-connections.json');
      const parsed = parseJsonObjectOutput<{ connections?: unknown[] }>(raw);
      if (parsed && Array.isArray(parsed.connections)) {
        return { success: true as const, data: parsed };
      }
      return res;
    }),
  getConntrackConnections: () =>
    dedupeRead('clash-connections-conntrack', () =>
      callBaseMethod<unknown>(Tachyon.AvailableMethods.CLASH_API, [
        Tachyon.AvailableClashAPIMethods.GET_CONNECTIONS,
        'conntrack',
      ]),
    ),
  getClashApiProxyLatency: async (
    tag: string,
    timeout = '8000',
    url?: string,
  ) =>
    callBaseMethod<Tachyon.GetClashApiProxyLatency>(
      Tachyon.AvailableMethods.CLASH_API,
      [
        Tachyon.AvailableClashAPIMethods.GET_PROXY_LATENCY,
        tag,
        timeout,
        ...(url ? [url] : []),
      ],
      { timeout: Math.max(25000, (Number(timeout) || 8000) * 2 + 8000) },
    ),
  getClashApiProxyLatencies: async (tags: string[]) =>
    callBaseMethod<Tachyon.GetClashApiProxyLatencies>(
      Tachyon.AvailableMethods.CLASH_API,
      [
        Tachyon.AvailableClashAPIMethods.GET_PROXY_LATENCIES,
        JSON.stringify(tags),
        '5000',
      ],
    ),
  getClashApiGroupLatency: async (
    tag: string,
    timeout = '10000',
    url?: string,
  ) =>
    callBaseMethod<Tachyon.GetClashApiGroupLatency>(
      Tachyon.AvailableMethods.CLASH_API,
      [
        Tachyon.AvailableClashAPIMethods.GET_GROUP_LATENCY,
        tag,
        timeout,
        ...(url ? [url] : []),
      ],
      { timeout: Math.max(25000, (Number(timeout) || 10000) * 2 + 8000) },
    ),
  setClashApiGroupProxy: async (group: string, proxy: string) =>
    callBaseMethod<unknown>(Tachyon.AvailableMethods.CLASH_API, [
      Tachyon.AvailableClashAPIMethods.SET_GROUP_PROXY,
      group,
      proxy,
    ]),
  closeClashApiConnection: async (connectionId: string) =>
    callBaseMethod<unknown>(Tachyon.AvailableMethods.CLASH_API, [
      Tachyon.AvailableClashAPIMethods.CLOSE_CONNECTION,
      connectionId,
    ]),
  closeAllClashApiConnections: async () =>
    callBaseMethod<unknown>(Tachyon.AvailableMethods.CLASH_API, [
      Tachyon.AvailableClashAPIMethods.CLOSE_ALL_CONNECTIONS,
    ]),
  enable: async () =>
    callBaseMethod<void>(Tachyon.AvailableMethods.ENABLE, [], {
      allowEmptyStdout: true,
    }),
  disable: async () =>
    callBaseMethod<void>(Tachyon.AvailableMethods.DISABLE, [], {
      allowEmptyStdout: true,
    }),
  globalCheck: async (masked = true) =>
    callBaseMethod<unknown>(Tachyon.AvailableMethods.GLOBAL_CHECK, [
      masked ? 'masked' : 'raw',
    ]),
  doctor: async (
    fix = false,
    opts?: { allowConfig?: boolean; async?: boolean },
  ) => {
    const args: string[] = [];
    if (fix) args.push('--fix');
    if (opts?.allowConfig) args.push('--allow-config');
    if (opts?.async) {
      const startRes = await callBaseMethod<{
        success?: boolean;
        async?: boolean;
        running?: boolean;
        job_id?: string;
        error?: string;
      }>(Tachyon.AvailableMethods.DOCTOR, [...args, '--async'], {
        timeout: 15000,
      });
      if (
        startRes.success &&
        startRes.data &&
        typeof startRes.data === 'object' &&
        startRes.data.async &&
        startRes.data.job_id
      ) {
        const deadline = Date.now() + 180000;
        while (Date.now() < deadline) {
          await new Promise((r) => setTimeout(r, 1200));
          const poll = await callBaseMethod<Record<string, unknown>>(
            Tachyon.AvailableMethods.DOCTOR,
            ['--status', startRes.data.job_id],
            { timeout: 15000 },
          );
          if (poll.success && poll.data && typeof poll.data === 'object') {
            if (poll.data.running === true) continue;
            return {
              success: poll.data.success !== false,
              data: poll.data,
            };
          }
        }
        return { success: false, error: 'Doctor request timed out' };
      }
      return startRes;
    }
    return callBaseMethod<string>(Tachyon.AvailableMethods.DOCTOR, args, {
      timeout: opts?.allowConfig ? 120000 : 90000,
    });
  },
  aiDoctor: async (query?: string) => {
    const startArgs = ['--async'];
    if (query) startArgs.push(query);
    const startRes = await callBaseMethod<{
      success?: boolean;
      async?: boolean;
      running?: boolean;
      job_id?: string;
      error?: string;
    }>(Tachyon.AvailableMethods.AI_DOCTOR, startArgs, {
      timeout: 15000,
    });

    if (
      startRes.success &&
      startRes.data &&
      typeof startRes.data === 'object'
    ) {
      if (startRes.data.async) {
        const deadline = Date.now() + 310000;
        while (Date.now() < deadline) {
          await new Promise((r) => setTimeout(r, 1500));
          const pollRes = await callBaseMethod<
            Record<string, unknown> & {
              running?: boolean;
              success?: boolean;
              error?: string;
            }
          >(Tachyon.AvailableMethods.AI_DOCTOR, ['--status'], {
            timeout: 10000,
          });
          if (
            pollRes.success &&
            pollRes.data &&
            typeof pollRes.data === 'object'
          ) {
            if (pollRes.data.running === true) continue;
            if (pollRes.data.success === false) {
              return {
                success: false as const,
                data: pollRes.data,
                error:
                  typeof pollRes.data.error === 'string'
                    ? pollRes.data.error
                    : undefined,
              };
            }
            return {
              success: true as const,
              data: pollRes.data,
            };
          }
        }
        return {
          success: false as const,
          error: 'AI Doctor request timed out',
        };
      } else if (startRes.data.success !== undefined) {
        if (startRes.data.success === false) {
          return {
            success: false as const,
            data: startRes.data,
            error:
              typeof startRes.data.error === 'string'
                ? startRes.data.error
                : undefined,
          };
        }
        return {
          success: true as const,
          data: startRes.data,
        };
      }
    }

    return callBaseMethod<unknown>(
      Tachyon.AvailableMethods.AI_DOCTOR,
      query ? [query] : [],
      {
        timeout: 185000,
      },
    );
  },
  aiDoctorLast: async () =>
    callBaseMethod<unknown>(Tachyon.AvailableMethods.AI_DOCTOR_LAST, [], {
      timeout: 10000,
    }),
  applyQuickFix: async (
    fixCode: string,
    opts?: { force?: boolean; dryRun?: boolean; async?: boolean },
  ) => {
    const args: string[] = [fixCode];
    if (opts?.force) args.push('--force');
    if (opts?.dryRun) args.push('--dry-run');
    if (opts?.async) {
      const startRes = await callBaseMethod<{
        success?: boolean;
        async?: boolean;
        running?: boolean;
        job_id?: string;
        message?: string;
      }>(Tachyon.AvailableMethods.APPLY_QUICK_FIX, [...args, '--async'], {
        timeout: 15000,
      });
      if (
        startRes.success &&
        startRes.data &&
        typeof startRes.data === 'object' &&
        startRes.data.async &&
        startRes.data.job_id
      ) {
        const deadline = Date.now() + 180000;
        while (Date.now() < deadline) {
          await new Promise((r) => setTimeout(r, 1000));
          const poll = await callBaseMethod<Record<string, unknown>>(
            Tachyon.AvailableMethods.APPLY_QUICK_FIX,
            ['--status', startRes.data.job_id],
            { timeout: 15000 },
          );
          if (poll.success && poll.data && typeof poll.data === 'object') {
            if (poll.data.running === true) continue;
            return {
              success: true as const,
              data: poll.data,
            };
          }
        }
        return { success: false as const, error: 'Quick fix timed out' };
      }
      return startRes;
    }
    return callBaseMethod<unknown>(
      Tachyon.AvailableMethods.APPLY_QUICK_FIX,
      args,
      { timeout: 90000 },
    );
  },
  getFixesCatalog: async () =>
    callBaseMethod<{
      success?: boolean;
      ok?: boolean;
      items?: Array<Record<string, unknown>>;
    }>(Tachyon.AvailableMethods.APPLY_QUICK_FIX, ['--catalog'], {
      timeout: 15000,
    }),
  getLanClients: async () =>
    callBaseMethod<{
      success: boolean;
      clients: Tachyon.LanClient[];
      total: number;
    }>(Tachyon.AvailableMethods.LAN_CLIENTS, [], {
      timeout: 10000,
    }),
  toggleClientBypass: async (ip: string) =>
    callBaseMethod<{
      success: boolean;
      ip: string;
      mode: 'proxied' | 'direct';
      message: string;
    }>(Tachyon.AvailableMethods.TOGGLE_CLIENT_BYPASS, [ip], { timeout: 15000 }),
  showConfig: async (masked = true) =>
    callBaseMethod<string>(
      Tachyon.AvailableMethods.SHOW_CONFIG,
      [masked ? 'masked' : 'raw'],
      { rawText: true },
    ),
  showTachyonCoreConfig: async (masked = true) =>
    callBaseMethod<string>(
      Tachyon.AvailableMethods.SHOW_TACHYON_CORE_CONFIG,
      [masked ? 'masked' : 'raw'],
      { rawText: true },
    ),
  generateBugReport: async () =>
    callBaseMethod<string>(Tachyon.AvailableMethods.BUG_REPORT, [], {
      timeout: 30000,
      rawText: true,
    }),
  checkLogs: async () => checkLogsWithFileFallback(false),
  checkTachyonCoreLogs: async () => checkLogsWithFileFallback(true),
  getSystemInfo: async () =>
    callBaseMethod<Tachyon.GetSystemInfo>(
      Tachyon.AvailableMethods.GET_SYSTEM_INFO,
      [],
      { timeout: 25000 },
    ),
  getEngineInfo: async () =>
    callBaseMethod<Tachyon.EngineInfo>(
      Tachyon.AvailableMethods.ENGINE_INFO,
      [],
      { timeout: GET_UI_STATE_RPC_TIMEOUT_MS },
    ),
  getServerCapabilities: async () =>
    callBaseMethod<Tachyon.GetServerCapabilities>(
      Tachyon.AvailableMethods.GET_SERVER_CAPABILITIES,
    ),
  getUiCapabilities: async () =>
    callBaseMethod<Tachyon.GetUiCapabilities>(
      Tachyon.AvailableMethods.GET_UI_CAPABILITIES,
    ),
  getUiState: async () =>
    callBaseMethod<Tachyon.UiState>(Tachyon.AvailableMethods.GET_UI_STATE, [], {
      timeout: GET_UI_STATE_RPC_TIMEOUT_MS,
    }),
  getLiteMode: async () =>
    callBaseMethod<{ success: boolean; lite_mode: number }>(
      Tachyon.AvailableMethods.GET_LITE_MODE,
    ),
  setLiteMode: async (enabled: boolean) =>
    callBaseMethod<{
      success: boolean;
      lite_mode: number;
      message?: string;
    }>(Tachyon.AvailableMethods.SET_LITE_MODE, [enabled ? '1' : '0']),
  serviceActionStart: async (action: Tachyon.ServiceAction) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SERVICE_ACTION_ASYNC, action],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseUiActionStartResult(response);

    if (
      (response.code ?? 0) !== 0 ||
      !parsedResponse?.success ||
      !parsedResponse.job_id
    ) {
      return uiActionFailure(
        response,
        parsedResponse,
        _('Service action failed'),
      );
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.UiActionStartResult>;
  },
  serviceActionStatus: async (jobId: string) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SERVICE_ACTION_STATUS, jobId],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseServiceActionState(response);

    if ((response.code ?? 0) !== 0 || !parsedResponse) {
      return uiActionFailure(
        response,
        parsedResponse,
        _('Service action failed'),
      );
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.ServiceActionState>;
  },
  waitServiceActionJob: async (jobId: string, startedAt = Date.now()) => {
    while (Date.now() - startedAt < SERVICE_ACTION_TIMEOUT_MS) {
      await sleep(SERVICE_ACTION_POLL_INTERVAL_MS);

      const response = await TachyonShellMethods.serviceActionStatus(jobId);

      if (!response.success) {
        return response;
      }

      if (response.data.running) {
        continue;
      }

      return response;
    }

    return {
      success: false,
      error: _('Operation timed out'),
    } as Tachyon.MethodFailureResponse;
  },
  latencyTestStart: async (
    latencyType: Tachyon.LatencyActionState['latency_type'],
    section: string,
    tag: string,
    timeout?: string,
  ) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.LATENCY_TEST_ASYNC,
        latencyType,
        section,
        tag,
        ...(timeout ? [timeout] : []),
      ],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseUiActionStartResult(response);

    if (
      (response.code ?? 0) !== 0 ||
      !parsedResponse?.success ||
      !parsedResponse.job_id
    ) {
      return uiActionFailure(
        response,
        parsedResponse,
        _('Latency test failed'),
      );
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.UiActionStartResult>;
  },
  latencyTestStatus: async (jobId: string) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.LATENCY_TEST_STATUS, jobId],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseLatencyActionState(response);

    if ((response.code ?? 0) !== 0 || !parsedResponse) {
      return uiActionFailure(
        response,
        parsedResponse,
        _('Latency test failed'),
      );
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.LatencyActionState>;
  },
  waitLatencyTestJob: async (
    jobId: string,
    startedAt = Date.now(),
    onProgress?: (state: Tachyon.LatencyActionState) => void,
  ) => {
    const transientRpc = createTransientRpcGraceTracker(
      UI_ACTION_TRANSIENT_RPC_GRACE_MS,
    );

    while (Date.now() - startedAt < LATENCY_TEST_TIMEOUT_MS) {
      await sleep(LATENCY_TEST_POLL_INTERVAL_MS);

      const response = await TachyonShellMethods.latencyTestStatus(jobId);

      if (!response.success) {
        if (transientRpc.shouldContinue(response.error)) {
          continue;
        }

        return response;
      }

      transientRpc.reset();
      if (onProgress) {
        onProgress(response.data);
      }
      if (response.data.running) {
        continue;
      }

      return response;
    }

    return {
      success: false,
      error: _('Operation timed out'),
    } as Tachyon.MethodFailureResponse;
  },
  uiActionAck: async (
    kind: 'service' | 'latency' | 'component' | 'subscription',
    jobId: string,
  ) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.UI_ACTION_ACK, kind, jobId],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseUiActionStartResult(response);

    if ((response.code ?? 0) !== 0 || !parsedResponse?.success) {
      return uiActionFailure(response, parsedResponse);
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.UiActionStartResult>;
  },
  componentActionStart: async (
    component: Tachyon.ComponentName,
    action: Tachyon.ComponentAction,
    targetVersion?: string,
  ) => {
    const args: string[] = [
      Tachyon.AvailableMethods.COMPONENT_ACTION_ASYNC,
      component,
      action,
    ];
    if (targetVersion) {
      args.push(targetVersion);
    }
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args,
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseComponentActionStartResult(response);

    if (
      (response.code ?? 0) !== 0 ||
      !parsedResponse?.success ||
      !parsedResponse.job_id
    ) {
      return componentActionFailure(response, parsedResponse);
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.ComponentActionStartResult>;
  },
  componentActionStatus: async (jobId: string) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.COMPONENT_ACTION_STATUS, jobId],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseComponentActionResult(response);

    if ((response.code ?? 0) !== 0 || !parsedResponse) {
      return componentActionFailure(response, parsedResponse);
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.ComponentActionResult>;
  },
  componentActionLog: async (jobId: string, offset = 0) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.COMPONENT_ACTION_LOG,
        jobId,
        String(Math.max(0, Math.floor(offset))),
      ],
      timeout: COMPONENT_ACTION_LOG_RPC_TIMEOUT_MS,
    });
    const parsedResponse =
      parseJsonObjectOutput<Tachyon.ComponentActionLogResult>(response.stdout);

    if ((response.code ?? 0) !== 0 || !parsedResponse) {
      return {
        success: false,
        error:
          parsedResponse?.success === false
            ? _('Operation log is not available')
            : response.stderr || _('Failed to read operation log'),
      } as Tachyon.MethodFailureResponse;
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.ComponentActionLogResult>;
  },
  componentUpdateCheckCache: async () =>
    callBaseMethod<Tachyon.ComponentUpdateCheckCache>(
      Tachyon.AvailableMethods.COMPONENT_UPDATE_CHECK_CACHE,
    ),
  componentListReleases: async (
    component: Tachyon.ComponentName,
    count = 5,
    page = 1,
  ) => {
    const args = [
      Tachyon.AvailableMethods.COMPONENT_LIST_RELEASES,
      component,
      String(count),
    ];
    if (page > 1) {
      args.push(String(page));
    }
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args,
      timeout: 25_000,
    });
    const parsed = parseJsonArrayOutput<Tachyon.ComponentRelease>(
      response.stdout,
    );

    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Failed to fetch releases'),
      } as Tachyon.MethodFailureResponse;
    }

    return {
      success: true,
      data: parsed,
    } as Tachyon.MethodSuccessResponse<Tachyon.ComponentRelease[]>;
  },
  componentInstallVersion: async (
    component: Tachyon.ComponentName,
    tag: string,
  ) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.COMPONENT_INSTALL_VERSION,
        component,
        tag,
      ],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Tachyon.ComponentActionResult>(
      response.stdout,
    );

    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Failed to install version'),
      } as Tachyon.MethodFailureResponse;
    }

    return {
      success: true,
      data: parsed,
    } as Tachyon.MethodSuccessResponse<Tachyon.ComponentActionResult>;
  },
  waitComponentActionJob: async (
    jobId: string,
    component: Tachyon.ComponentName,
    action: Tachyon.ComponentAction,
    expectedLatestVersion?: string,
    onPhaseChange?: (phase: string, message?: string) => void,
  ) => {
    const jobStartedAt = Date.now();
    const isSelfUpdate =
      component === 'tachyon' &&
      (action === 'install' ||
        action === 'reinstall' ||
        action === 'install_version');
    const targetVersion = expectedLatestVersion || '';
    // Version before the update started: confirms an install even when the
    // expected target version is unknown.
    let baselineVersion = '';
    if (isSelfUpdate) {
      baselineVersion = await readTachyonVersion();
    }
    let selfUpdateVersionMatchedAt = 0;
    const transientRpc = createTransientRpcGraceTracker(
      COMPONENT_ACTION_TRANSIENT_RPC_GRACE_MS,
    );

    const versionsMatch = (a: string, b: string) => {
      const cleanA = a.replace(/^v/i, '').trim();
      const cleanB = b.replace(/^v/i, '').trim();
      return cleanA === cleanB;
    };

    const isDifferentVersion = Boolean(
      targetVersion && !versionsMatch(targetVersion, baselineVersion),
    );

    // A self-update restarts the service mid-worker: the worker can die
    // before writing its result, the state file can stay "running" forever
    // (recycled pid), and RPC can go away during the swap. The installed
    // version is the only reliable ground truth when upgrading across versions.
    const confirmedByVersion = async () => {
      if (!isSelfUpdate) return '';
      if (
        Date.now() - jobStartedAt <
        COMPONENT_ACTION_MIN_ELAPSED_FOR_SELF_UPDATE_MS
      ) {
        return '';
      }
      const version = await readTachyonVersion();
      if (!version) return '';
      if (isDifferentVersion && versionsMatch(version, targetVersion)) {
        return version;
      }
      if (
        !targetVersion &&
        baselineVersion &&
        !versionsMatch(version, baselineVersion)
      ) {
        return version;
      }
      return '';
    };

    // A reinstall of the same version never changes the version string, so
    // version-based confirmation can never match. Equality with the baseline
    // is the confirmation — but only once the job is no longer running and only
    // when target version matches baseline (or is unspecified).
    const confirmedSameVersionReinstall = async () => {
      if (!isSelfUpdate || !baselineVersion) {
        return '';
      }
      if (targetVersion && !versionsMatch(targetVersion, baselineVersion)) {
        return '';
      }
      const version = await readTachyonVersion();
      if (version && versionsMatch(version, baselineVersion)) {
        return version;
      }
      return '';
    };

    // Version confirmation must be stable for a short settle window: the
    // package files are replaced mid-install, and a read can catch a moment
    // where the new version is already visible but the install is not over.
    const settleVersion = async (version: string) => {
      if (!selfUpdateVersionMatchedAt) {
        selfUpdateVersionMatchedAt = Date.now();
        return false;
      }
      if (
        Date.now() - selfUpdateVersionMatchedAt <
        COMPONENT_ACTION_SELF_UPDATE_SETTLE_MS
      ) {
        return false;
      }
      if (isDifferentVersion) {
        if ((await confirmedByVersion()) === version) {
          return true;
        }
      } else {
        if ((await confirmedSameVersionReinstall()) === version) {
          return true;
        }
      }
      selfUpdateVersionMatchedAt = 0;
      return false;
    };

    const selfUpdateResult = (installedVersion: string) =>
      ({
        success: true,
        data: {
          success: true,
          component,
          action,
          message: translate('Tachyon has been installed'),
          current_version: installedVersion,
          latest_version: expectedLatestVersion,
          changed: true,
          status: 'latest',
        },
      }) as Tachyon.MethodSuccessResponse<Tachyon.ComponentActionResult>;

    const jobDoneResult = (
      data: Tachyon.ComponentActionResult,
    ): Tachyon.MethodSuccessResponse<Tachyon.ComponentActionResult> => ({
      success: true,
      data,
    });

    let lastPhase = '';

    while (true) {
      await sleep(COMPONENT_ACTION_POLL_INTERVAL_MS);

      const stateResponse = await readComponentActionState(jobId);

      // Track phase changes for UI updates
      if (
        stateResponse &&
        stateResponse.phase &&
        stateResponse.phase !== lastPhase
      ) {
        lastPhase = stateResponse.phase;
        if (onPhaseChange) {
          onPhaseChange(stateResponse.phase, stateResponse.message);
        }
      }

      // Hard ceiling: the modal must never hang forever. Report whatever we
      // actually know and close it.
      if (
        isSelfUpdate &&
        Date.now() - jobStartedAt >=
          COMPONENT_ACTION_SELF_UPDATE_HARD_TIMEOUT_MS
      ) {
        if (stateResponse && !stateResponse.running) {
          return jobDoneResult(stateResponse);
        }
        const version = await readTachyonVersion();
        if (targetVersion && version && version !== targetVersion) {
          return {
            success: false,
            error: _('Tachyon update did not complete within the timeout'),
          } as Tachyon.MethodFailureResponse;
        }
        return selfUpdateResult(version || baselineVersion);
      }

      if (
        !isSelfUpdate &&
        Date.now() - jobStartedAt >= COMPONENT_ACTION_GENERAL_HARD_TIMEOUT_MS
      ) {
        if (stateResponse && !stateResponse.running) {
          return jobDoneResult(stateResponse);
        }
        return {
          success: false,
          error: _('Component action timed out'),
        } as Tachyon.MethodFailureResponse;
      }

      // The job is over according to the state file.
      if (stateResponse && !stateResponse.running) {
        if (isSelfUpdate && stateResponse.success === false) {
          const version =
            (await confirmedByVersion()) ||
            (await confirmedSameVersionReinstall());
          if (version) {
            if (await settleVersion(version)) {
              return selfUpdateResult(version);
            }
            continue;
          }
        }
        return jobDoneResult(stateResponse);
      }

      const statusResponse = await executeShellCommand({
        command: '/usr/bin/tachyon',
        args: [Tachyon.AvailableMethods.COMPONENT_ACTION_STATUS, jobId],
        timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
      });
      const parsedResponse = parseComponentActionResult(statusResponse);

      if ((statusResponse.code ?? 0) !== 0 || !parsedResponse) {
        const failure = componentActionFailure(statusResponse, parsedResponse);
        const isBackendStuck =
          Date.now() - jobStartedAt >= COMPONENT_ACTION_TRANSIENT_RPC_GRACE_MS;

        if (stateResponse?.running && !isBackendStuck) {
          transientRpc.reset();
          continue;
        }

        if (
          !isBackendStuck &&
          (await isComponentActionStillRunning(jobId, component, action))
        ) {
          transientRpc.reset();
          continue;
        }

        if (isSelfUpdate) {
          const version =
            (await confirmedByVersion()) ||
            (await confirmedSameVersionReinstall());
          if (version) {
            if (await settleVersion(version)) {
              return selfUpdateResult(version);
            }
            continue;
          }

          // A self-update replaces the package mid-flight: RPC failures are
          // expected during the swap window and must not fail the operation.
          transientRpc.reset();
          continue;
        }

        if (transientRpc.shouldContinue(failure.error)) {
          continue;
        }

        return failure;
      }

      transientRpc.reset();
      if (parsedResponse.running) {
        if (isSelfUpdate && isDifferentVersion) {
          const version = await confirmedByVersion();
          if (version && (await settleVersion(version))) {
            return selfUpdateResult(version);
          }
        }
        continue;
      }

      if (isSelfUpdate && parsedResponse.success === false) {
        const version =
          (await confirmedByVersion()) ||
          (await confirmedSameVersionReinstall());
        if (version) {
          if (await settleVersion(version)) {
            return selfUpdateResult(version);
          }
          continue;
        }
      }

      return jobDoneResult(parsedResponse);
    }
  },
  subscriptionUpdateStart: async (
    section?: string,
    sourceIndex?: number | string,
  ) => {
    const startArgs = [
      Tachyon.AvailableMethods.SUBSCRIPTION_UPDATE_ASYNC,
      ...(section ? [section] : []),
      ...(section && sourceIndex !== undefined && sourceIndex !== ''
        ? [String(sourceIndex)]
        : []),
    ];
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: startArgs,
      timeout: SUBSCRIPTION_UPDATE_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseSubscriptionUpdateStartResult(response);

    if (
      (response.code ?? 0) !== 0 ||
      !parsedResponse?.success ||
      !parsedResponse.job_id
    ) {
      return {
        success: false,
        error:
          parsedResponse?.message ||
          response.stderr ||
          _('Subscription update failed'),
      } as Tachyon.MethodFailureResponse;
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.SubscriptionUpdateStartResult>;
  },
  subscriptionUpdateStatus: async (jobId: string) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SUBSCRIPTION_UPDATE_STATUS, jobId],
      timeout: SUBSCRIPTION_UPDATE_RPC_TIMEOUT_MS,
    });
    const parsedResponse = parseSubscriptionUpdateJobState(response);

    if ((response.code ?? 0) !== 0 || !parsedResponse) {
      return {
        success: false,
        error: response.stderr || _('Subscription update failed'),
      } as Tachyon.MethodFailureResponse;
    }

    return {
      success: true,
      data: parsedResponse,
    } as Tachyon.MethodSuccessResponse<Tachyon.SubscriptionUpdateJobState>;
  },
  waitSubscriptionUpdateJob: async (jobId: string) => {
    const transientRpc = createTransientRpcGraceTracker(
      UI_ACTION_TRANSIENT_RPC_GRACE_MS,
    );

    while (true) {
      await sleep(SUBSCRIPTION_UPDATE_POLL_INTERVAL_MS);

      const response =
        await TachyonShellMethods.subscriptionUpdateStatus(jobId);

      if (!response.success) {
        if (transientRpc.shouldContinue(response.error)) {
          continue;
        }

        return response;
      }

      transientRpc.reset();
      if (response.data.running) {
        continue;
      }

      return response;
    }
  },

  getWatchdogStatus: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: ['watchdog', 'status'],
      timeout: 5000,
    });
    let running = false;
    try {
      const raw = (response.stdout || '').trim();
      if (raw.startsWith('{')) {
        const parsed = JSON.parse(raw);
        if (typeof parsed?.running === 'boolean') {
          running = parsed.running;
        } else if (typeof parsed?.active === 'boolean') {
          running = parsed.active;
        }
      } else if (
        /running|active/i.test(raw) &&
        !/stopped|inactive/i.test(raw)
      ) {
        running = (response.code ?? 1) === 0;
      }
    } catch (_e) {
      running = false;
    }
    return {
      success: true,
      data: { running },
    } as Tachyon.MethodSuccessResponse<{ running: boolean }>;
  },

  watchdogStart: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: ['watchdog_start'],
      timeout: 8000,
    });
    return {
      success: (response.code ?? 1) === 0,
    } as Tachyon.MethodResponse<void>;
  },

  watchdogStop: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: ['watchdog_stop'],
      timeout: 8000,
    });
    return {
      success: (response.code ?? 1) === 0,
    } as Tachyon.MethodResponse<void>;
  },

  /**
   * Run an arbitrary UCI command via shell — used for saving Smart Detect
   * settings and per-device routing IPs from the Advanced Settings panel.
   */
  uciRunCommand: async (args: string[]) => {
    const response = await executeShellCommand({
      command: '/sbin/uci',
      args,
      timeout: 5000,
    });
    return {
      success: (response.code ?? 1) === 0,
    } as Tachyon.MethodResponse<void>;
  },

  startFuzzer: async (
    engine: Tachyon.FuzzerEngine = 'desync',
    target: Tachyon.FuzzerTarget = 'youtube',
    customUrl?: string,
    ruleSection?: string,
    customFile?: string,
    mode?: Tachyon.FuzzerMode | string,
    timeoutSeconds?: number,
    deviceProfile?: string,
  ): Promise<Tachyon.MethodResponse<Tachyon.FuzzerStartResponse>> => {
    const args: string[] = [
      Tachyon.AvailableMethods.FUZZER_START,
      engine,
      target,
    ];
    if (customUrl) args.push(customUrl);
    else args.push('');
    if (ruleSection) args.push(ruleSection);
    else args.push('');
    if (customFile) args.push(customFile);
    else args.push('');
    const normalizedProfile = String(deviceProfile || '').trim();
    if (mode || timeoutSeconds !== undefined || normalizedProfile) {
      args.push(mode || 'presets');
    }
    if (
      (timeoutSeconds !== undefined && timeoutSeconds !== null) ||
      normalizedProfile
    ) {
      args.push(String(timeoutSeconds ?? 2700));
    }
    if (normalizedProfile) {
      args.push(normalizedProfile);
    }

    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args,
      timeout: 30000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerStartResponse>(
      response.stdout,
    );
    if ((response.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error: parsed?.error || response.stderr || _('Failed to start fuzzer'),
    };
  },

  getFuzzerStatus: async (): Promise<
    Tachyon.MethodResponse<Tachyon.FuzzerState>
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_STATUS],
      timeout: 15000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerState>(response.stdout);
    if ((response.code ?? 1) === 0 && parsed) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error: response.stderr || _('Failed to get fuzzer status'),
    };
  },

  stopFuzzer: async (): Promise<Tachyon.MethodResponse<void>> => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_STOP],
      timeout: 15000,
    });
    if ((response.code ?? 1) === 0) {
      return { success: true, data: undefined };
    }
    return {
      success: false,
      error: response.stderr || _('Failed to stop fuzzer'),
    };
  },

  startFuzzerInspect: async (
    target: string,
    customTargets = '',
    brute = false,
    verifyKb = 64,
    probeProtocols = true,
  ): Promise<Tachyon.MethodResponse<Tachyon.FuzzerInspectStatusResponse>> => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.FUZZER_INSPECT_START,
        target,
        customTargets,
        brute ? '1' : '0',
        String(verifyKb),
        probeProtocols ? '1' : '0',
      ],
      timeout: 30000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerInspectStatusResponse>(
      response.stdout,
    );
    if ((response.code ?? 1) === 0 && parsed?.success) {
      return { success: true, data: parsed };
    }
    return {
      success: false,
      error:
        parsed?.error || response.stderr || _('Failed to start path inspector'),
    };
  },

  getFuzzerInspectStatus: async (): Promise<
    Tachyon.MethodResponse<Tachyon.FuzzerInspectStatusResponse>
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_INSPECT_STATUS],
      timeout: 15000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerInspectStatusResponse>(
      response.stdout,
    );
    if ((response.code ?? 1) === 0 && parsed) {
      return { success: true, data: parsed };
    }
    return {
      success: false,
      error: response.stderr || _('Failed to get path inspector status'),
    };
  },

  stopFuzzerInspect: async (): Promise<Tachyon.MethodResponse<void>> => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_INSPECT_STOP],
      timeout: 15000,
    });
    if ((response.code ?? 1) === 0) {
      return { success: true, data: undefined };
    }
    return {
      success: false,
      error: response.stderr || _('Failed to stop path inspector'),
    };
  },

  applyFuzzerStrategy: async (
    engine: string,
    args: string,
    targetRule?: string,
  ): Promise<Tachyon.MethodResponse<Tachyon.FuzzerApplyResponse>> => {
    const trimmedTarget = String(targetRule || '').trim();
    if (
      !trimmedTarget ||
      trimmedTarget === 'global' ||
      trimmedTarget === 'default'
    ) {
      return {
        success: false,
        error: _('Select a routing section or outbound source'),
      };
    }

    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.FUZZER_APPLY,
        engine,
        args,
        trimmedTarget,
      ],
      timeout: 30000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerApplyResponse>(
      response.stdout,
    );
    if ((response.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error: parsed?.error || response.stderr || _('Failed to apply strategy'),
    };
  },

  getFuzzerStrategies: async (
    mode?: Tachyon.FuzzerMode | string,
    engineFilter?: string,
    target?: string,
  ): Promise<
    Tachyon.MethodResponse<{
      available_engines?: {
        desync?: boolean;
      };
      desync?: Tachyon.FuzzerStrategyDefinition[];
    }>
  > => {
    type FuzzerStrategiesData = {
      available_engines?: {
        desync?: boolean;
      };
      desync?: Tachyon.FuzzerStrategyDefinition[];
    };
    const args: string[] = [Tachyon.AvailableMethods.FUZZER_STRATEGIES];
    const trimmedTarget = String(target || '').trim();
    const trimmedEngine = String(engineFilter || '').trim();
    if (trimmedTarget) {
      args.push(mode || 'presets', trimmedEngine, trimmedTarget);
    } else if (trimmedEngine) {
      args.push(mode || 'presets', trimmedEngine);
    } else if (mode) {
      args.push(mode);
    }

    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args,
      timeout: 15000,
    });
    const parsed = parseJsonObjectOutput<FuzzerStrategiesData>(response.stdout);
    if ((response.code ?? 1) === 0 && parsed) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error: response.stderr || _('Failed to get fuzzer strategies'),
    };
  },

  getFuzzerDeviceProfiles: async (): Promise<
    Tachyon.MethodResponse<Tachyon.FuzzerDeviceProfilesResponse>
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_DEVICE_PROFILES],
      timeout: 15000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerDeviceProfilesResponse>(
      response.stdout,
    );
    if ((response.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error:
        parsed?.error || response.stderr || _('Failed to load device profiles'),
    };
  },

  applyFuzzerDeviceStrategy: async (
    payload: Tachyon.FuzzerApplyDevicePayload,
  ): Promise<Tachyon.MethodResponse<Tachyon.FuzzerApplyDeviceResponse>> => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.FUZZER_APPLY_DEVICE,
        JSON.stringify(payload),
      ],
      timeout: 60000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerApplyDeviceResponse>(
      response.stdout,
    );
    if ((response.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error:
        parsed?.error ||
        response.stderr ||
        _('Failed to apply device-scoped strategy'),
    };
  },

  fuzzerAiSynthesize: async (
    engine: string,
    target: string,
    customUrl?: string,
    userPrompt?: string,
  ): Promise<Tachyon.MethodResponse<Tachyon.FuzzerAiSynthesizeResponse>> => {
    const asyncArgs: string[] = [
      Tachyon.AvailableMethods.FUZZER_AI_SYNTHESIZE,
      'async',
      engine,
      target,
      customUrl || '',
    ];
    if (userPrompt) asyncArgs.push(userPrompt);

    const startRes = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: asyncArgs,
      timeout: 15000,
    });

    let startParsed:
      | (Tachyon.FuzzerAiSynthesizeResponse & {
          async?: boolean;
          running?: boolean;
        })
      | null = null;
    try {
      startParsed = JSON.parse(startRes?.stdout?.trim() || '{}');
    } catch {
      startParsed = null;
    }

    if ((startRes?.code ?? 1) === 0 && startParsed && startParsed.async) {
      const deadline = Date.now() + 170000;
      while (Date.now() < deadline) {
        await new Promise((r) => setTimeout(r, 1500));
        const pollRes = await executeShellCommand({
          command: '/usr/bin/tachyon',
          args: [Tachyon.AvailableMethods.FUZZER_AI_SYNTHESIZE, 'status'],
          timeout: 10000,
        });
        let pollParsed:
          | (Tachyon.FuzzerAiSynthesizeResponse & { running?: boolean })
          | null = null;
        try {
          pollParsed = JSON.parse(pollRes?.stdout?.trim() || '{}');
        } catch {
          pollParsed = null;
        }
        if (!pollParsed) continue;
        if (pollParsed.running === true) continue;
        if (pollParsed.success) {
          return {
            success: true,
            data: pollParsed,
          };
        }
        return {
          success: false,
          error: pollParsed.error || _('Failed to synthesize AI strategies'),
        };
      }
      return {
        success: false,
        error: _('AI synthesis timed out waiting for LLM response'),
      };
    }

    if (
      (startRes?.code ?? 1) === 0 &&
      startParsed &&
      startParsed.success === true &&
      Array.isArray(startParsed.strategies)
    ) {
      return {
        success: true,
        data: startParsed,
      };
    }

    if (startParsed && startParsed.success === false && startParsed.error) {
      return {
        success: false,
        error: startParsed.error,
      };
    }

    const args: string[] = [
      Tachyon.AvailableMethods.FUZZER_AI_SYNTHESIZE,
      engine,
      target,
    ];
    if (customUrl) args.push(customUrl);
    else args.push('');
    if (userPrompt) args.push(userPrompt);

    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args,
      timeout: 120000,
    });

    let parsed: Tachyon.FuzzerAiSynthesizeResponse | null = null;
    try {
      parsed = JSON.parse(
        response?.stdout?.trim() || '{}',
      ) as Tachyon.FuzzerAiSynthesizeResponse;
    } catch {
      parsed = null;
    }

    if ((response?.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error:
        parsed?.error ||
        response?.stderr ||
        _('Failed to synthesize AI strategies'),
    };
  },

  getFuzzerPatterns: async (): Promise<
    Tachyon.MethodResponse<{ patterns: Tachyon.FuzzerPatternsConfig }>
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_GET_PATTERNS],
      timeout: 8000,
    });

    let parsed: {
      success: boolean;
      patterns: Tachyon.FuzzerPatternsConfig;
    } | null = null;
    try {
      parsed = JSON.parse(response.stdout?.trim() || '{}');
    } catch {
      parsed = null;
    }

    if ((response.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: parsed,
      };
    }
    return {
      success: false,
      error: response.stderr || _('Failed to get fuzzer patterns'),
    };
  },

  saveFuzzerPatterns: async (
    patterns: Tachyon.FuzzerPatternsConfig,
  ): Promise<Tachyon.MethodResponse<{ message: string }>> => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.FUZZER_SAVE_PATTERNS,
        JSON.stringify(patterns),
      ],
      timeout: 10000,
    });

    let parsed: { success: boolean; message?: string; error?: string } | null =
      null;
    try {
      parsed = JSON.parse(response.stdout?.trim() || '{}');
    } catch {
      parsed = null;
    }

    if ((response.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: { message: parsed.message || _('Patterns saved successfully') },
      };
    }
    return {
      success: false,
      error:
        parsed?.error || response.stderr || _('Failed to save fuzzer patterns'),
    };
  },

  resetFuzzerPatterns: async (): Promise<
    Tachyon.MethodResponse<{
      patterns: Tachyon.FuzzerPatternsConfig;
      message: string;
    }>
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_RESET_PATTERNS],
      timeout: 8000,
    });

    let parsed: {
      success: boolean;
      message?: string;
      patterns?: Tachyon.FuzzerPatternsConfig;
      error?: string;
    } | null = null;
    try {
      parsed = JSON.parse(response.stdout?.trim() || '{}');
    } catch {
      parsed = null;
    }

    if ((response.code ?? 1) === 0 && parsed && parsed.success) {
      return {
        success: true,
        data: {
          message: parsed.message || _('Patterns reset to factory defaults'),
          patterns: parsed.patterns as Tachyon.FuzzerPatternsConfig,
        },
      };
    }
    return {
      success: false,
      error:
        parsed?.error ||
        response.stderr ||
        _('Failed to reset fuzzer patterns'),
    };
  },

  detectFuzzerDpi: async (target: string, customUrl?: string) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.FUZZER_DETECT_DPI,
        target,
        ...(customUrl ? [customUrl] : []),
      ],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerDetectDpiResponse>(
      response.stdout,
    );

    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Failed to detect DPI type'),
      };
    }
    return {
      success: true,
      data: parsed,
    };
  },

  autoApplyFuzzerStrategy: async (targetRule?: string) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.FUZZER_AUTO_APPLY,
        ...(targetRule ? [targetRule] : []),
      ],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerAutoApplyResponse>(
      response.stdout,
    );

    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          parsed?.error ||
          response.stderr ||
          _('Failed to auto-apply strategy'),
      };
    }
    return {
      success: true,
      data: parsed,
    };
  },

  getFuzzerHistory: async (limit?: number) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_HISTORY, String(limit || 20)],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Tachyon.FuzzerHistoryResult>(
      response.stdout,
    );

    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Failed to get fuzzer history'),
      };
    }
    return {
      success: true,
      data: parsed,
    };
  },

  clearFuzzerHistory: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.FUZZER_CLEAR_HISTORY],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<{
      success: boolean;
      error?: string;
    }>(response.stdout);

    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error: response.stderr || _('Failed to clear fuzzer history'),
      };
    }
    return {
      success: true,
      data: { message: _('History cleared') },
    };
  },

  startDnsBenchmark: async (): Promise<
    Tachyon.MethodResponse<{ message: string; running: boolean }>
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.DNS_BENCHMARK_ASYNC],
      timeout: 10000,
    });
    const parsed = parseJsonObjectOutput<{
      success: boolean;
      message: string;
      running: boolean;
      error?: string;
    }>(response.stdout);

    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          parsed?.error ||
          response.stderr ||
          _('Failed to start DNS benchmark'),
      };
    }
    return {
      success: true,
      data: { message: parsed.message, running: parsed.running },
    };
  },

  getDnsBenchmarkStatus: async (): Promise<
    Tachyon.MethodResponse<Tachyon.DnsBenchmarkState>
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.DNS_BENCHMARK_STATUS],
      timeout: 8000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.DnsBenchmarkState>(
      response.stdout,
    );

    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Failed to get DNS benchmark status'),
      };
    }
    return {
      success: true,
      data: parsed,
    };
  },

  stopDnsBenchmark: async (): Promise<Tachyon.MethodResponse<void>> => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.DNS_BENCHMARK_STOP],
      timeout: 8000,
    });
    if ((response.code ?? 0) === 0) {
      return { success: true, data: undefined };
    }
    return {
      success: false,
      error: response.stderr || _('Failed to stop DNS benchmark'),
    };
  },

  applyDnsBenchmark: async (
    recommendation?: Tachyon.DnsBenchmarkRecommendation,
  ): Promise<
    Tachyon.MethodResponse<{
      message: string;
      recommendation?: Tachyon.DnsBenchmarkRecommendation;
    }>
  > => {
    const args: string[] = [Tachyon.AvailableMethods.DNS_BENCHMARK_APPLY];
    if (recommendation && typeof recommendation === 'object') {
      args.push(JSON.stringify(recommendation));
    }
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args,
      timeout: 30000,
    });
    const parsed = parseJsonObjectOutput<{
      success: boolean;
      message?: string;
      error?: string;
      recommendation?: Tachyon.DnsBenchmarkRecommendation;
    }>(response.stdout);

    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          parsed?.error ||
          response.stderr ||
          _('Failed to apply DNS configuration'),
      };
    }
    return {
      success: true,
      data: {
        message: parsed.message || _('Configuration applied'),
        recommendation: parsed.recommendation,
      },
    };
  },

  leakCheck: async (
    onProgress?: (progress: number, stage: string) => void,
    plus = false,
  ): Promise<Tachyon.MethodResponse<Tachyon.LeakCheckResult>> => {
    // 1. Attempt asynchronous leak check execution to avoid LuCI RPC / browser XHR timeout
    const startResponse = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.LEAK_CHECK_ASYNC,
        ...(plus ? ['plus'] : []),
      ],
      timeout: 5000,
    });

    const startParsed = parseJsonObjectOutput<{
      success?: boolean;
      job_id?: string;
      error?: string;
    }>(startResponse.stdout);

    if (
      (startResponse.code ?? 0) === 0 &&
      startParsed?.success &&
      startParsed.job_id
    ) {
      const jobId = startParsed.job_id;
      const startedAt = Date.now();
      const MAX_WAIT_MS = plus ? 55000 : 35000;
      const POLL_INTERVAL_MS = 800;

      while (Date.now() - startedAt < MAX_WAIT_MS) {
        await sleep(POLL_INTERVAL_MS);

        const statusResponse = await executeShellCommand({
          command: '/usr/bin/tachyon',
          args: [Tachyon.AvailableMethods.LEAK_CHECK_STATUS, jobId],
          timeout: 4000,
        });

        const statusParsed = parseJsonObjectOutput<Tachyon.LeakCheckJobState>(
          statusResponse.stdout,
        );

        if (statusParsed) {
          if (typeof statusParsed.progress === 'number' && onProgress) {
            onProgress(statusParsed.progress, statusParsed.stage || '');
          }

          if (!statusParsed.running) {
            if (statusParsed.success && statusParsed.data) {
              return {
                success: true,
                data: statusParsed.data,
              };
            }
            return {
              success: false,
              error:
                statusParsed.error ||
                _('Failed to execute IP and DNS leak check'),
            };
          }
        }
      }

      return {
        success: false,
        error: _('IP and DNS leak check timed out'),
      };
    }

    // 2. Fallback to direct synchronous execution if async mode is not supported
    const syncResponse = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.LEAK_CHECK, ...(plus ? ['plus'] : [])],
      timeout: plus ? 55000 : 35000,
    });
    const parsed = parseJsonObjectOutput<Tachyon.LeakCheckResult>(
      syncResponse.stdout,
    );

    if ((syncResponse.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error:
          syncResponse.stderr || _('Failed to execute IP and DNS leak check'),
      };
    }
    return {
      success: true,
      data: parsed,
    };
  },

  startSpeedtest: async (
    sizeMb = 25,
    section = 'direct',
    mirror = 'cloudflare',
  ) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.SPEEDTEST_START,
        String(sizeMb),
        section,
        mirror,
      ],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Speedtest failed'),
      };
    }
    return { success: true, data: parsed };
  },

  getSpeedtestStatus: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SPEEDTEST_STATUS],
      timeout: 5000,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Speedtest status failed'),
      };
    }
    return { success: true, data: parsed };
  },

  cancelSpeedtest: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SPEEDTEST_CANCEL],
      timeout: 5000,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    return { success: (response.code ?? 0) === 0, data: parsed || {} };
  },

  runMtuAutoScan: async (target = '1.1.1.1') => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.MTU_AUTO_SCAN, target],
      timeout: 30000,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed) {
      return { success: false, error: response.stderr || _('MTU scan failed') };
    }
    return { success: true, data: parsed };
  },

  getDesyncScoreboard: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.DESYNC_SCOREBOARD],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed) {
      return {
        success: false,
        error: response.stderr || _('Failed to load L3 scoreboard'),
      };
    }
    return { success: true, data: parsed };
  },

  exportTransferTicket: async () => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.TICKET_EXPORT],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error: String(
          parsed?.error ||
            response.stderr ||
            _('Failed to export transfer ticket'),
        ),
      };
    }
    return { success: true, data: parsed };
  },

  importTransferTicket: async (ticket: string) => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.TICKET_IMPORT, ticket],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error: String(
          parsed?.error ||
            response.stderr ||
            _('Failed to import transfer ticket'),
        ),
      };
    }
    return { success: true, data: parsed };
  },

  getDeviceEnrollStatus: async () => {
    try {
      const res = await fetch('/api/device-enroll/status', {
        method: 'GET',
        credentials: 'same-origin',
        cache: 'no-store',
      });
      const parsed = (await res.json().catch(() => null)) as Record<
        string,
        unknown
      > | null;
      if (!res.ok || !parsed?.ok) {
        return {
          success: false as const,
          error: String(parsed?.error || `HTTP ${res.status}`),
        };
      }
      return { success: true as const, data: parsed };
    } catch (err) {
      return {
        success: false as const,
        error: err instanceof Error ? err.message : String(err || 'Error'),
      };
    }
  },

  startDeviceEnroll: async (params: {
    panel_url?: string;
    invite_uri?: string;
    device_name?: string;
  }) => {
    try {
      const res = await fetch('/api/device-enroll/start', {
        method: 'POST',
        credentials: 'same-origin',
        cache: 'no-store',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(params),
      });
      const parsed = (await res.json().catch(() => null)) as Record<
        string,
        unknown
      > | null;
      if (!res.ok || !parsed?.ok) {
        return {
          success: false as const,
          error: String(parsed?.error || `HTTP ${res.status}`),
        };
      }
      return { success: true as const, data: parsed };
    } catch (err) {
      return {
        success: false as const,
        error: err instanceof Error ? err.message : String(err || 'Error'),
      };
    }
  },

  pollDeviceEnroll: async () => {
    try {
      const res = await fetch('/api/device-enroll/poll', {
        method: 'POST',
        credentials: 'same-origin',
        cache: 'no-store',
        headers: { 'Content-Type': 'application/json' },
        body: '{}',
      });
      const parsed = (await res.json().catch(() => null)) as Record<
        string,
        unknown
      > | null;
      if (!res.ok || !parsed?.ok) {
        return {
          success: false as const,
          error: String(parsed?.error || `HTTP ${res.status}`),
        };
      }
      return { success: true as const, data: parsed };
    } catch (err) {
      return {
        success: false as const,
        error: err instanceof Error ? err.message : String(err || 'Error'),
      };
    }
  },

  syncDeviceEnroll: async () => {
    try {
      const res = await fetch('/api/device-enroll/sync', {
        method: 'POST',
        credentials: 'same-origin',
        cache: 'no-store',
        headers: { 'Content-Type': 'application/json' },
        body: '{}',
      });
      const parsed = (await res.json().catch(() => null)) as Record<
        string,
        unknown
      > | null;
      if (!res.ok || !parsed?.ok) {
        return {
          success: false as const,
          error: String(parsed?.error || `HTTP ${res.status}`),
        };
      }
      return { success: true as const, data: parsed };
    } catch (err) {
      return {
        success: false as const,
        error: err instanceof Error ? err.message : String(err || 'Error'),
      };
    }
  },

  createOfflineEnrollRequest: async (params: {
    device_name?: string;
    invite_uri?: string;
  }) => {
    try {
      const res = await fetch('/api/device-enroll/offline-request', {
        method: 'POST',
        credentials: 'same-origin',
        cache: 'no-store',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(params),
      });
      const parsed = (await res.json().catch(() => null)) as Record<
        string,
        unknown
      > | null;
      if (!res.ok || !parsed?.ok) {
        return {
          success: false as const,
          error: String(parsed?.error || `HTTP ${res.status}`),
        };
      }
      return { success: true as const, data: parsed };
    } catch (err) {
      return {
        success: false as const,
        error: err instanceof Error ? err.message : String(err || 'Error'),
      };
    }
  },

  importDeviceEnrollBundle: async (params: {
    bundle: unknown;
    expected_panel_fp: string;
    trusted_panel_pub_key?: string;
  }) => {
    try {
      const res = await fetch('/api/device-enroll/import-bundle', {
        method: 'POST',
        credentials: 'same-origin',
        cache: 'no-store',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(params),
      });
      const parsed = (await res.json().catch(() => null)) as Record<
        string,
        unknown
      > | null;
      if (!res.ok || !parsed?.ok) {
        return {
          success: false as const,
          error: String(parsed?.error || `HTTP ${res.status}`),
        };
      }
      return { success: true as const, data: parsed };
    } catch (err) {
      return {
        success: false as const,
        error: err instanceof Error ? err.message : String(err || 'Error'),
      };
    }
  },

  unlinkDeviceEnroll: async () => {
    try {
      const res = await fetch('/api/device-enroll', {
        method: 'DELETE',
        credentials: 'same-origin',
        cache: 'no-store',
      });
      const parsed = (await res.json().catch(() => null)) as Record<
        string,
        unknown
      > | null;
      if (!res.ok || !parsed?.ok) {
        return {
          success: false as const,
          error: String(parsed?.error || `HTTP ${res.status}`),
        };
      }
      return { success: true as const, data: parsed };
    } catch (err) {
      return {
        success: false as const,
        error: err instanceof Error ? err.message : String(err || 'Error'),
      };
    }
  },

  editionPreflight: async (
    targetEdition: Tachyon.EditionName,
    withCore: boolean,
  ): Promise<
    | Tachyon.MethodSuccessResponse<Tachyon.EditionPreflightResult>
    | Tachyon.MethodFailureResponse
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.EDITION_PREFLIGHT,
        targetEdition,
        withCore ? 'true' : 'false',
      ],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Tachyon.EditionPreflightResult>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          (parsed as { error?: string } | null)?.error ||
          response.stderr ||
          _('Failed to check edition switch readiness'),
      };
    }
    return { success: true, data: parsed };
  },

  switchEdition: async (
    targetEdition: Tachyon.EditionName,
    withCore: boolean,
  ): Promise<
    | Tachyon.MethodSuccessResponse<Tachyon.SwitchEditionResult>
    | Tachyon.MethodFailureResponse
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [
        Tachyon.AvailableMethods.SWITCH_EDITION,
        targetEdition,
        withCore ? 'true' : 'false',
      ],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Tachyon.SwitchEditionResult>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          parsed?.error ||
          parsed?.message ||
          response.stderr ||
          _('Failed to start edition switch'),
      };
    }
    return { success: true, data: parsed };
  },

  safeUpdateStatus: async (): Promise<
    | Tachyon.MethodSuccessResponse<Record<string, unknown>>
    | Tachyon.MethodFailureResponse
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SAFE_UPDATE_STATUS],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          (parsed as { error?: string } | null)?.error ||
          response.stderr ||
          _('Failed to fetch safe update status'),
      };
    }
    return { success: true, data: parsed };
  },

  safeUpdateConfirm: async (): Promise<
    | Tachyon.MethodSuccessResponse<Record<string, unknown>>
    | Tachyon.MethodFailureResponse
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SAFE_UPDATE_CONFIRM],
      timeout: UI_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          (parsed as { error?: string } | null)?.error ||
          response.stderr ||
          _('Failed to confirm update'),
      };
    }
    return { success: true, data: parsed };
  },

  safeUpdateRollback: async (): Promise<
    | Tachyon.MethodSuccessResponse<Record<string, unknown>>
    | Tachyon.MethodFailureResponse
  > => {
    const response = await executeShellCommand({
      command: '/usr/bin/tachyon',
      args: [Tachyon.AvailableMethods.SAFE_UPDATE_ROLLBACK],
      timeout: COMPONENT_ACTION_RPC_TIMEOUT_MS,
    });
    const parsed = parseJsonObjectOutput<Record<string, unknown>>(
      response.stdout,
    );
    if ((response.code ?? 0) !== 0 || !parsed?.success) {
      return {
        success: false,
        error:
          (parsed as { error?: string } | null)?.error ||
          response.stderr ||
          _('Failed to rollback update'),
      };
    }
    return { success: true, data: parsed };
  },

  getClashConfigs: async () =>
    callBaseMethod<Tachyon.ClashConfigsResult>(
      Tachyon.AvailableMethods.CLASH_API,
      ['get_configs'],
    ),

  setClashMode: async (mode: string) =>
    callBaseMethod<Tachyon.ClashConfigsResult>(
      Tachyon.AvailableMethods.CLASH_API,
      ['set_mode', mode],
    ),

  getProxyLink: async (name: string) =>
    callBaseMethod<{ link?: string; uri?: string }>(
      Tachyon.AvailableMethods.CLASH_API,
      ['get_proxy_link', name],
    ),

  getCoreMetrics: async () =>
    callBaseMethod<{ metrics?: string } | string>(
      Tachyon.AvailableMethods.CLASH_API,
      ['get_metrics'],
    ),

  getCoreReloadPlan: async () =>
    callBaseMethod<Tachyon.CoreReloadPlanResult>(
      Tachyon.AvailableMethods.CLASH_API,
      ['reload_plan'],
    ),

  pingTailscalePeer: async (address: string, endpoint = '', timeoutMs = 3000) =>
    callBaseMethod<Tachyon.TailscalePingResult>(
      Tachyon.AvailableMethods.CLASH_API,
      ['tailscale_ping', address, endpoint, String(timeoutMs)],
      { timeout: timeoutMs + 5000 },
    ),
};
