/* eslint-disable @typescript-eslint/no-explicit-any */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const execMock = vi.hoisted(() => {
  (globalThis as any)._ = (msg: string) => msg;
  return vi.fn();
});

vi.mock('../../../../helpers', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../../helpers')>();
  return {
    ...actual,
    executeShellCommand: execMock,
  };
});

import { TachyonShellMethods } from '../../../methods/shell';
import { extractAiChatAnswer } from '../partials/renderAiChatModal';

describe('renderAiChatModal extractAiChatAnswer', () => {
  it('surfaces concrete backend error instead of generic message', () => {
    const out = extractAiChatAnswer({
      success: false,
      error: 'RPC timeout after 25s',
    });
    expect(out).toContain('Failed to receive response from AI service.');
    expect(out).toContain('RPC timeout after 25s');
  });

  it('prepends llm_error warning when local fallback runs', () => {
    const out = extractAiChatAnswer({
      success: true,
      data: {
        mode: 'local_fallback',
        llm_error: 'HTTP 401 от LLM: unauthorized',
        report: 'Local diagnostics report',
      },
    });
    expect(out).toContain('⚠️ LLM: HTTP 401 от LLM: unauthorized');
    expect(out).toContain('Local diagnostics report');
  });

  it('returns plain report when LLM responds without errors', () => {
    const out = extractAiChatAnswer({
      success: true,
      data: {
        report: 'All checks passed',
        llm_error: null,
      },
    });
    expect(out).toBe('All checks passed');
  });
});

describe('TachyonShellMethods.aiDoctor async polling', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    execMock.mockReset();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('polls --status after --async and returns final report', async () => {
    execMock
      .mockResolvedValueOnce({
        code: 0,
        stdout: JSON.stringify({
          success: true,
          async: true,
          running: true,
          job_id: 'rust-ai-doc-1',
        }),
        stderr: '',
      })
      .mockResolvedValueOnce({
        code: 0,
        stdout: JSON.stringify({
          success: true,
          async: true,
          running: true,
          job_id: 'rust-ai-doc-1',
        }),
        stderr: '',
      })
      .mockResolvedValueOnce({
        code: 0,
        stdout: JSON.stringify({
          success: true,
          async: false,
          running: false,
          completed: true,
          report: 'YouTube reachable',
        }),
        stderr: '',
      });

    const promise = TachyonShellMethods.aiDoctor('Check YouTube');
    await vi.advanceTimersByTimeAsync(1600);
    await vi.advanceTimersByTimeAsync(1600);
    const res = (await promise) as { success: boolean; data?: any };

    expect(res.success).toBe(true);
    expect(res.data?.report).toBe('YouTube reachable');
    expect(execMock).toHaveBeenNthCalledWith(
      1,
      expect.objectContaining({
        args: ['ai_doctor', '--async', 'Check YouTube'],
      }),
    );
    expect(execMock).toHaveBeenNthCalledWith(
      2,
      expect.objectContaining({ args: ['ai_doctor', '--status'] }),
    );
    expect(execMock).toHaveBeenNthCalledWith(
      3,
      expect.objectContaining({ args: ['ai_doctor', '--status'] }),
    );
  });

  it('propagates failure error returned by --status payload', async () => {
    execMock
      .mockResolvedValueOnce({
        code: 0,
        stdout: JSON.stringify({
          success: true,
          async: true,
          running: true,
        }),
        stderr: '',
      })
      .mockResolvedValueOnce({
        code: 0,
        stdout: JSON.stringify({
          success: false,
          running: false,
          error: 'Provider timeout',
        }),
        stderr: '',
      });

    const promise = TachyonShellMethods.aiDoctor('Check DNS');
    await vi.advanceTimersByTimeAsync(1600);
    const res = (await promise) as { success: boolean; error?: string };

    expect(res.success).toBe(false);
    expect(res.error).toBe('Provider timeout');
  });
});
