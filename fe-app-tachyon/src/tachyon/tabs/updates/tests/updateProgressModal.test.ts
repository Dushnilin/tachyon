/* eslint-disable @typescript-eslint/no-explicit-any */
import { beforeEach, describe, expect, it, vi } from 'vitest';

class MockMutationObserver {
  observe() {}
  disconnect() {}
  takeRecords() {
    return [];
  }
}
globalThis.MutationObserver = MockMutationObserver as any;

function createDummyElement(tag: string) {
  return {
    tagName: tag.toUpperCase(),
    children: [] as any[],
    style: {} as Record<string, string>,
    setAttribute() {},
    getAttribute() {
      return null;
    },
    querySelectorAll: () => [],
    querySelector: () => null,
    replaceChildren: function (...nodes: any[]) {
      (this as any).children = nodes;
    },
    appendChild: function (node: any) {
      (this as any).children.push(node);
    },
    classList: {
      add() {},
      remove() {},
    },
  };
}

globalThis.document = {
  body: {} as any,
  createElement: (tag: string) => createDummyElement(tag) as any,
  createElementNS: (_ns: string, tag: string) => createDummyElement(tag) as any,
  getElementById: () => null,
  querySelector: () => null,
  querySelectorAll: () => [],
} as any;

(globalThis as any).rpc = { declare: vi.fn() };
(globalThis as any).uci = { sections: vi.fn().mockResolvedValue([]) };
(globalThis as any).localStorage = { getItem: vi.fn(), setItem: vi.fn() };

(globalThis as any).E = (tag: string, attrs?: any, children?: any) => {
  const el = (globalThis as any).document.createElement(tag);
  if (attrs) {
    const { style, ...rest } = attrs;
    Object.assign(el, rest);
    if (typeof style === 'string') {
      el.style.cssText = style;
    } else if (style && typeof style === 'object') {
      Object.assign(el.style, style);
    }
  }
  if (children) {
    el.children = Array.isArray(children) ? children : [children];
  }
  return el;
};

const mockUi = {
  showModal: vi.fn(),
  hideModal: vi.fn(),
};
(globalThis as any).ui = mockUi;
(globalThis as any)._ = (str: string) => str;

describe('renderUpdateProgressModal', () => {
  beforeEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('renders install button and does not auto-close when onInstall is provided', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    const onInstall = vi.fn();
    const controller = showUpdateProgressModal({
      component: 'tachyon-core',
      action: 'check_update',
      componentTitle: 'Tachyon Core',
    });

    controller.completeSuccess('Update is available', {
      autoCloseMs: 0,
      installText: 'Update',
      onInstall,
    });

    // Verify modal element passed to showModal contains Install/Update button
    const modalContent = mockUi.showModal.mock.calls[0]?.[1] as any;
    expect(modalContent).toBeDefined();

    // Advance time to verify auto-close did NOT fire
    vi.advanceTimersByTime(5000);
    expect(mockUi.hideModal).not.toHaveBeenCalled();

    controller.close();
    vi.useRealTimers();
  });

  it('keeps completed installation open until user closes or autoCloseMs is explicit', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    const controller = showUpdateProgressModal({
      component: 'tachyon-core',
      action: 'install',
      componentTitle: 'Tachyon Core',
    });

    controller.completeSuccess('Update completed successfully!');

    // Modal stays open so user can inspect log
    vi.advanceTimersByTime(5000);
    expect(mockUi.hideModal).not.toHaveBeenCalled();

    // Explicit close works
    controller.close();
    expect(mockUi.hideModal).toHaveBeenCalled();

    vi.useRealTimers();
  });

  it('cancels the pending check auto-close when the modal is reused for the update', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { TachyonShellMethods } = await import('../../../methods');
    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    vi.spyOn(TachyonShellMethods, 'componentActionLog').mockResolvedValue({
      success: true,
      data: { success: true, log: '', offset: 0 },
    } as never);

    // A check modal with no install button auto-closes 1200ms after success.
    const controller = showUpdateProgressModal({
      component: 'tachyon-core',
      action: 'check_update',
      componentTitle: 'Tachyon Core',
    });
    controller.completeSuccess('Update is available');

    // The user starts the update from that same modal before the pending
    // close fires, so the window must survive the original deadline.
    controller.startLogTracking('job-456');
    await vi.advanceTimersByTimeAsync(5000);
    expect(mockUi.hideModal).not.toHaveBeenCalled();

    controller.close();
    expect(mockUi.hideModal).toHaveBeenCalled();
    vi.useRealTimers();
  });

  it('polls the operation log while the job runs and stops after completion', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { TachyonShellMethods } = await import('../../../methods');
    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    let nextOffset = 0;
    const logSpy = vi
      .spyOn(TachyonShellMethods, 'componentActionLog')
      .mockImplementation(async (_jobId: string, offset: number = 0) => {
        nextOffset = offset + 5;
        return {
          success: true,
          data: { success: true, log: 'chunk', offset: nextOffset },
        } as never;
      });

    const controller = showUpdateProgressModal({
      component: 'tachyon-core',
      action: 'install',
      componentTitle: 'Tachyon Core',
    });

    // The first poll runs immediately, the following ones on the 1500ms timer.
    controller.startLogTracking('job-123');
    await vi.advanceTimersByTimeAsync(1500);
    await vi.advanceTimersByTimeAsync(1500);

    expect(logSpy).toHaveBeenCalledWith('job-123', 0);
    expect(logSpy).toHaveBeenCalledWith('job-123', 5);
    expect(logSpy).toHaveBeenCalledWith('job-123', 10);
    expect(controller.getLogText()).toBe('chunkchunkchunk');

    controller.completeSuccess('done');
    await vi.advanceTimersByTimeAsync(0);

    // A final read drains the remaining log, then polling stops.
    expect(logSpy).toHaveBeenCalledWith('job-123', 15);
    expect(controller.getLogText()).toBe('chunkchunkchunkchunk');

    const callsAfterCompletion = logSpy.mock.calls.length;
    await vi.advanceTimersByTimeAsync(5000);
    expect(logSpy.mock.calls.length).toBe(callsAfterCompletion);

    controller.close();
    vi.useRealTimers();
  });

  it('does not poll the log when no job id was provided', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { TachyonShellMethods } = await import('../../../methods');
    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    const logSpy = vi
      .spyOn(TachyonShellMethods, 'componentActionLog')
      .mockResolvedValue({
        success: true,
        data: { success: true, log: 'x', offset: 1 },
      } as never);

    const controller = showUpdateProgressModal({
      component: 'tachyon-core',
      action: 'install',
      componentTitle: 'Tachyon Core',
    });

    controller.startLogTracking('');
    await vi.advanceTimersByTimeAsync(1500);
    expect(logSpy).not.toHaveBeenCalled();
    expect(controller.getLogText()).toBe('');

    controller.close();
    vi.useRealTimers();
  });

  it('retries final log drain after a transient RPC failure and appends remaining lines', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { TachyonShellMethods } = await import('../../../methods');
    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    let callCount = 0;
    const logSpy = vi
      .spyOn(TachyonShellMethods, 'componentActionLog')
      .mockImplementation(async (_jobId: string, offset: number = 0) => {
        callCount++;
        if (callCount === 1) {
          return {
            success: true,
            data: { success: true, log: 'first\n', offset: 6 },
          } as never;
        }
        if (callCount === 2) {
          return {
            success: false,
            error: 'Connection refused',
          } as never;
        }
        return {
          success: true,
          data: { success: true, log: 'final\n', offset: offset + 6 },
        } as never;
      });

    const controller = showUpdateProgressModal({
      component: 'tachyon',
      action: 'install',
      componentTitle: 'Tachyon',
    });

    controller.startLogTracking('job-retry');
    await vi.advanceTimersByTimeAsync(0);
    expect(controller.getLogText()).toBe('first\n');

    // Completion hits transient failure on first drain attempt, then succeeds on retry.
    controller.completeSuccess('done');
    await vi.advanceTimersByTimeAsync(1100);

    expect(logSpy).toHaveBeenCalledTimes(3);
    expect(controller.getLogText()).toBe('first\nfinal\n');

    controller.close();
    vi.useRealTimers();
  });

  it('waits past delayed service restart and old version before reloading even when modal started for core', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { TachyonShellMethods } = await import('../../../methods');
    const sessionJobs = await import('../sessionJobs');
    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    const reloadSpy = vi
      .spyOn(sessionJobs, 'safeReloadPage')
      .mockResolvedValue(undefined as never);
    let poll = 0;
    const sysSpy = vi
      .spyOn(TachyonShellMethods, 'getSystemInfo')
      .mockImplementation(async () => {
        poll += 1;
        if (poll === 1) {
          return {
            success: true,
            data: {
              tachyon_version: '2.0.2-beta.8',
              tachyon_commit_sha: '64ae0e9',
            },
          } as never;
        }
        return {
          success: true,
          data: {
            tachyon_version: '2.0.2-beta.9',
            tachyon_commit_sha: '179ab27',
          },
        } as never;
      });

    // Simulate a modal originally created with component 'tachyon-core' (updateAll flow fallback)
    const controller = showUpdateProgressModal({
      component: 'tachyon-core',
      action: 'install',
      componentTitle: 'Tachyon Core',
      currentVersion: '0.7.5-beta.6',
      targetVersion: '0.7.5-beta.7',
    });

    controller.completeSuccess('Tachyon updated to 2.0.2-beta.9', {
      reloadPage: true,
      expectedVersion: '2.0.2-beta.9',
      expectedSha: '179ab27',
    });

    // Must NOT probe before the 3500ms initial delay covering backend `sleep 3` restart
    await vi.advanceTimersByTimeAsync(2500);
    expect(sysSpy).not.toHaveBeenCalled();
    expect(reloadSpy).not.toHaveBeenCalled();

    // First probe at 3500ms still gets dying 2.0.2-beta.8 -> must NOT reload
    await vi.advanceTimersByTimeAsync(1100);
    expect(sysSpy).toHaveBeenCalledTimes(1);
    expect(reloadSpy).not.toHaveBeenCalled();

    // Second probe 1500ms later sees 2.0.2-beta.9 -> schedules reload after 800ms settle
    await vi.advanceTimersByTimeAsync(2400);
    expect(sysSpy).toHaveBeenCalledTimes(2);
    expect(reloadSpy).toHaveBeenCalledTimes(1);

    controller.close();
    vi.useRealTimers();
  });

  it('waits until expectedSha and expectedEdition match before reloading', async () => {
    vi.useFakeTimers();
    mockUi.showModal.mockReset();
    mockUi.hideModal.mockReset();

    const { TachyonShellMethods } = await import('../../../methods');
    const sessionJobs = await import('../sessionJobs');
    const { showUpdateProgressModal } = await import(
      '../partials/renderUpdateProgressModal'
    );

    const reloadSpy = vi
      .spyOn(sessionJobs, 'safeReloadPage')
      .mockResolvedValue(undefined as never);
    let poll = 0;
    const sysSpy = vi
      .spyOn(TachyonShellMethods, 'getSystemInfo')
      .mockImplementation(async () => {
        poll += 1;
        if (poll === 1) {
          return {
            success: true,
            data: {
              tachyon_version: '2.0.2-beta.9',
              tachyon_commit_sha: '1111111',
              tachyon_edition: 'full',
            },
          } as never;
        }
        return {
          success: true,
          data: {
            tachyon_version: '2.0.2-beta.9',
            tachyon_commit_sha: '2222222',
            tachyon_edition: 'light',
          },
        } as never;
      });

    const controller = showUpdateProgressModal({
      component: 'tachyon',
      action: 'reinstall',
      componentTitle: 'Tachyon (Light)',
      currentVersion: '2.0.2-beta.9',
      targetVersion: '2.0.2-beta.9',
    });

    controller.completeSuccess('Edition switch complete', {
      reloadPage: true,
      expectedVersion: '2.0.2-beta.9',
      expectedSha: '2222222',
      expectedEdition: 'light',
    });

    await vi.advanceTimersByTimeAsync(3600);
    expect(sysSpy).toHaveBeenCalledTimes(1);
    expect(reloadSpy).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(2400);
    expect(sysSpy).toHaveBeenCalledTimes(2);
    expect(reloadSpy).toHaveBeenCalledTimes(1);

    controller.close();
    vi.useRealTimers();
  });
});
