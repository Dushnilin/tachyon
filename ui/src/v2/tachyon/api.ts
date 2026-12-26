// @ts-nocheck
/* eslint-disable */
import { withTimeout } from '../helpers';

export async function createBaseApiRequest<T>(
  fetchFn: () => Promise<Response>,
  options?: {
    timeoutMs?: number;
    operationName?: string;
    timeoutMessage?: string;
  },
): Promise<IBaseApiResponse<T>> {
  const wrappedFn = () =>
    options?.timeoutMs && options?.operationName
      ? withTimeout(
          fetchFn(),
          options.timeoutMs,
          options.operationName,
          options.timeoutMessage,
        )
      : fetchFn();

  try {
    const response = await wrappedFn();

    if (!response.ok) {
      const rawBody =
        typeof response.text === 'function'
          ? await response.text().catch(() => '')
          : '';
      let parsedMsg = '';
      if (rawBody) {
        try {
          const errJson = JSON.parse(rawBody) as {
            error?: unknown;
            message?: unknown;
            detail?: unknown;
          };
          const candidate =
            errJson?.error ?? errJson?.message ?? errJson?.detail;
          if (typeof candidate === 'string' && candidate.trim()) {
            parsedMsg = candidate.trim();
          }
        } catch {
          parsedMsg = rawBody.trim();
        }
      }
      return {
        success: false as const,
        message:
          parsedMsg ||
          `${_('HTTP error')} ${response.status}: ${response.statusText}`,
      };
    }

    if (response.status === 204) {
      return {
        success: true as const,
        data: undefined as unknown as T,
      };
    }

    const data: T = await response.json();

    return {
      success: true as const,
      data,
    };
  } catch (e) {
    return {
      success: false as const,
      message: e instanceof Error ? e.message : _('Unknown error'),
    };
  }
}

export type IBaseApiResponse<T> =
  | {
      success: true;
      data: T;
    }
  | {
      success: false;
      message: string;
    };
