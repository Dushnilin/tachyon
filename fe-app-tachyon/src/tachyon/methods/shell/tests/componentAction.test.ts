import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  executeShellCommand: vi.fn(),
  fsRead: vi.fn(),
}));

vi.mock('../../../../helpers', () => ({
  executeShellCommand: mocks.executeShellCommand,
}));

import { TachyonShellMethods } from '../index';

describe('TachyonShellMethods.componentAction', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    mocks.executeShellCommand.mockReset();
    mocks.fsRead.mockReset();
    vi.stubGlobal('fs', {
      read: mocks.fsRead,
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('does not fail Tachyon self-update when status polling disappears after package replacement', async () => {
    let showVersionCalls = 0;
    mocks.fsRead.mockRejectedValue(new Error('Access denied'));
    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: '',
          stderr: 'Unknown command',
          code: 1,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: showVersionCalls++ === 0 ? '0.7.17.10\n' : '0.7.17.11\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'install',
      '0.7.17.11',
    );

    await vi.advanceTimersByTimeAsync(45000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        component: 'tachyon',
        action: 'install',
        message: 'Tachyon has been installed',
        current_version: '0.7.17.11',
        latest_version: '0.7.17.11',
        changed: true,
        status: 'latest',
      },
    });
  });

  it('returns the backend component action start error message', async () => {
    mocks.executeShellCommand.mockResolvedValue({
      stdout: JSON.stringify({
        success: false,
        message: 'Another component action is already running',
      }),
      stderr: '',
      code: 1,
    });

    await expect(
      TachyonShellMethods.componentActionStart('tachyon-core', 'install'),
    ).resolves.toEqual({
      success: false,
      error: 'Another component action is already running',
    });
  });

  it('keeps following a component job after the former browser-side wait timeout while the backend reports it running', async () => {
    let stateReads = 0;

    mocks.fsRead.mockImplementation(() =>
      Promise.resolve(
        JSON.stringify(
          stateReads++ < 401
            ? {
                success: true,
                running: true,
                component: 'tachyon-core',
                action: 'check_update',
                message: 'Component action is running',
                job_id: 'job-1',
              }
            : {
                success: true,
                running: false,
                component: 'tachyon-core',
                action: 'check_update',
                message: 'tachyon-core is up to date',
                current_version: '0.3.10',
                latest_version: '0.3.10',
                changed: false,
                status: 'latest',
              },
        ),
      ),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: JSON.stringify({
            success: true,
            running: true,
            component: 'tachyon-core',
            action: 'check_update',
            message: 'Component action is running',
            job_id: 'job-1',
          }),
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon-core',
      'check_update',
    );

    await vi.advanceTimersByTimeAsync(10 * 60 * 1000 + 3000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        running: false,
        component: 'tachyon-core',
        action: 'check_update',
        message: 'tachyon-core is up to date',
        current_version: '0.3.10',
        latest_version: '0.3.10',
        changed: false,
        status: 'latest',
      },
    });
  });

  it('keeps waiting when status polling briefly fails but UI state still reports the job running', async () => {
    mocks.fsRead
      .mockRejectedValueOnce(new Error('State is temporarily unavailable'))
      .mockResolvedValueOnce(
        JSON.stringify({
          success: true,
          running: false,
          component: 'tachyon-core',
          action: 'install',
          message: 'tachyon-core has been installed',
          current_version: '0.3.10',
          latest_version: '0.3.10',
          changed: true,
          status: 'latest',
        }),
      );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: '',
          stderr: 'Component action job was not found',
          code: 1,
        });
      }

      if (args[0] === 'get_ui_state') {
        return Promise.resolve({
          stdout: JSON.stringify({
            service: {
              tachyon: {
                running: 0,
                enabled: 1,
                status: 'stopped but enabled',
                dns_configured: 0,
              },
              tachyon_core: {
                running: 0,
                enabled: 1,
                status: 'stopped but enabled',
              },
            },
            capabilities: {
              tachyon_core_tailscale: 0,
              server_inbounds_enabled_count: 0,
            },
            actions: {
              service: [],
              latency: [],
              component: [
                {
                  success: true,
                  running: true,
                  component: 'tachyon-core',
                  action: 'install',
                  message: 'Component action is running',
                  job_id: 'job-1',
                },
              ],
              subscription: [],
            },
          }),
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon-core',
      'install',
    );

    await vi.advanceTimersByTimeAsync(3000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        running: false,
        component: 'tachyon-core',
        action: 'install',
        message: 'tachyon-core has been installed',
        current_version: '0.3.10',
        latest_version: '0.3.10',
        changed: true,
        status: 'latest',
      },
    });
    expect(mocks.executeShellCommand).toHaveBeenCalledWith({
      command: '/usr/bin/tachyon',
      args: ['get_ui_state'],
      timeout: 15000,
    });
  });

  it('keeps waiting through a transient RPC reply loss until the action state settles', async () => {
    mocks.fsRead
      .mockRejectedValueOnce(new Error('State is temporarily unavailable'))
      .mockResolvedValueOnce(
        JSON.stringify({
          success: true,
          running: false,
          component: 'tachyon-core',
          action: 'check_update',
          message: 'tachyon-core is up to date',
          current_version: '0.3.10',
          latest_version: '0.3.10',
          changed: false,
          status: 'latest',
        }),
      );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: '',
          stderr: 'No related RPC reply',
          code: 1,
        });
      }

      if (args[0] === 'get_ui_state') {
        return Promise.resolve({
          stdout: '',
          stderr: 'No related RPC reply',
          code: 1,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon-core',
      'check_update',
    );

    await vi.advanceTimersByTimeAsync(3000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        running: false,
        component: 'tachyon-core',
        action: 'check_update',
        message: 'tachyon-core is up to date',
        current_version: '0.3.10',
        latest_version: '0.3.10',
        changed: false,
        status: 'latest',
      },
    });
  });

  it('completes a Tachyon self-update when the backend is stuck reporting the job running (worker pid recycled, RPC eventually fails)', async () => {
    let rpcCalls = 0;

    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        success: true,
        running: true,
        component: 'tachyon',
        action: 'reinstall',
        message: 'Component action is running',
        job_id: 'job-1',
      }),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        rpcCalls++;
        if (rpcCalls <= 4) {
          return Promise.resolve({
            stdout: JSON.stringify({
              success: true,
              running: true,
              component: 'tachyon',
              action: 'reinstall',
              message: 'Component action is running',
              job_id: 'job-1',
            }),
            stderr: '',
            code: 0,
          });
        }
        return Promise.resolve({
          stdout: '',
          stderr: 'Connection refused',
          code: 1,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.2.78\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'reinstall',
      '1.2.78',
    );

    await vi.advanceTimersByTimeAsync(45000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        component: 'tachyon',
        action: 'reinstall',
        message: 'Tachyon has been installed',
        current_version: '1.2.78',
        latest_version: '1.2.78',
        changed: true,
        status: 'latest',
      },
    });
  });

  it('treats a stale job state as success for a Tachyon self-update when the installed version matches', async () => {
    let stateReads = 0;

    const stateFactory = () =>
      stateReads++ < 4
        ? {
            success: true,
            running: true,
            component: 'tachyon',
            action: 'reinstall',
            message: 'Component action is running',
            job_id: 'job-1',
          }
        : {
            success: false,
            running: false,
            component: 'tachyon',
            action: 'reinstall',
            message:
              'Component action job is stale or the worker process exited unexpectedly',
            job_id: 'job-1',
          };

    mocks.fsRead.mockImplementation(() =>
      Promise.resolve(JSON.stringify(stateFactory())),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: JSON.stringify(stateFactory()),
          stderr: '',
          code: 0,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.2.78\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'reinstall',
      '1.2.78',
    );

    await vi.advanceTimersByTimeAsync(10000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        component: 'tachyon',
        action: 'reinstall',
        message: 'Tachyon has been installed',
        current_version: '1.2.78',
        latest_version: '1.2.78',
        changed: true,
        status: 'latest',
      },
    });
  });

  it('keeps reporting the stale error when the installed version did not change', async () => {
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        success: false,
        running: false,
        component: 'tachyon',
        action: 'reinstall',
        message:
          'Component action job is stale or the worker process exited unexpectedly',
        job_id: 'job-1',
      }),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: JSON.stringify({
            success: false,
            running: false,
            component: 'tachyon',
            action: 'reinstall',
            message:
              'Component action job is stale or the worker process exited unexpectedly',
            job_id: 'job-1',
          }),
          stderr: '',
          code: 0,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.2.77\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'reinstall',
      '1.2.78',
    );

    await vi.advanceTimersByTimeAsync(5000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: false,
        running: false,
        component: 'tachyon',
        action: 'reinstall',
        message:
          'Component action job is stale or the worker process exited unexpectedly',
        job_id: 'job-1',
      },
    });
  });

  it('completes a same-version Tachyon reinstall as success when the target version is unknown and the job is stale', async () => {
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        success: false,
        running: false,
        component: 'tachyon',
        action: 'reinstall',
        message:
          'Component action job is stale or the worker process exited unexpectedly',
        job_id: 'job-1',
      }),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: '',
          stderr: 'Unknown command',
          code: 1,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.2.77\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'reinstall',
    );

    await vi.advanceTimersByTimeAsync(5000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        component: 'tachyon',
        action: 'reinstall',
        message: 'Tachyon has been installed',
        current_version: '1.2.77',
        latest_version: undefined,
        changed: true,
        status: 'latest',
      },
    });
  });

  it('completes a same-version Tachyon install as success when target version matches baseline and job is stale', async () => {
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        success: false,
        running: false,
        component: 'tachyon',
        action: 'install',
        message:
          'Component action job is stale or the worker process exited unexpectedly',
        job_id: 'job-1',
      }),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: '',
          stderr: 'Unknown command',
          code: 1,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.2.77\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'install',
      '1.2.77',
    );

    await vi.advanceTimersByTimeAsync(5000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        component: 'tachyon',
        action: 'install',
        message: 'Tachyon has been installed',
        current_version: '1.2.77',
        latest_version: '1.2.77',
        changed: true,
        status: 'latest',
      },
    });
  });

  it('closes the modal with success when a self-update never confirms and the hard timeout is reached', async () => {
    mocks.fsRead.mockRejectedValue(new Error('Access denied'));
    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: '',
          stderr: 'Unknown command',
          code: 1,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.2.77\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'install',
    );

    await vi.advanceTimersByTimeAsync(121000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        component: 'tachyon',
        action: 'install',
        message: 'Tachyon has been installed',
        current_version: '1.2.77',
        latest_version: undefined,
        changed: true,
        status: 'latest',
      },
    });
  });

  it('fails a self-update on the hard timeout when the target version is known but never reached', async () => {
    mocks.fsRead.mockResolvedValue(
      JSON.stringify({
        success: true,
        running: true,
        component: 'tachyon',
        action: 'reinstall',
        message: 'Component action is running',
        job_id: 'job-1',
      }),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: JSON.stringify({
            success: true,
            running: true,
            component: 'tachyon',
            action: 'reinstall',
            message: 'Component action is running',
            job_id: 'job-1',
          }),
          stderr: '',
          code: 0,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.2.77\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'reinstall',
      '1.2.78',
    );

    await vi.advanceTimersByTimeAsync(121000);

    await expect(responsePromise).resolves.toEqual({
      success: false,
      error: 'Tachyon update did not complete within the timeout',
    });
  });

  it('does not prematurely confirm same-release Tachyon update while the background job is still running', async () => {
    let jobFinished = false;

    mocks.fsRead.mockImplementation(() =>
      Promise.resolve(
        JSON.stringify({
          success: true,
          running: !jobFinished,
          component: 'tachyon',
          action: 'install',
          message: jobFinished
            ? 'Tachyon has been installed'
            : 'Component action is running',
          current_version: '1.3.4',
          latest_version: '1.3.4',
          job_id: 'job-1',
        }),
      ),
    );

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: JSON.stringify({
            success: true,
            running: !jobFinished,
            component: 'tachyon',
            action: 'install',
            message: jobFinished
              ? 'Tachyon has been installed'
              : 'Component action is running',
            current_version: '1.3.4',
            latest_version: '1.3.4',
            job_id: 'job-1',
          }),
          stderr: '',
          code: 0,
        });
      }

      if (args[0] === 'show_version') {
        return Promise.resolve({
          stdout: '1.3.4\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-1',
      'tachyon',
      'install',
      '1.3.4',
    );

    // After 5 seconds, job is still running: must not resolve yet
    await vi.advanceTimersByTimeAsync(5000);
    let resolved = false;
    responsePromise.then(() => {
      resolved = true;
    });
    await Promise.resolve();
    expect(resolved).toBe(false);

    // Now job finishes in backend
    jobFinished = true;
    await vi.advanceTimersByTimeAsync(3000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        running: false,
        component: 'tachyon',
        action: 'install',
        message: 'Tachyon has been installed',
        current_version: '1.3.4',
        latest_version: '1.3.4',
        job_id: 'job-1',
      },
    });
  });

  it('confirms cross-version Tachyon self-update early when show_version settles on the new version even if status reports running', async () => {
    let showVersionCalls = 0;

    mocks.fsRead.mockImplementation((path: string) => {
      if (path === '/var/run/tachyon/component-actions/job-cross.json') {
        return Promise.resolve(
          JSON.stringify({
            success: true,
            running: true,
            component: 'tachyon',
            action: 'install',
            message: 'Updating...',
            job_id: 'job-cross',
          }),
        );
      }
      return Promise.reject(new Error('ENOENT'));
    });

    mocks.executeShellCommand.mockImplementation(({ args }) => {
      if (args[0] === 'component_action_status') {
        return Promise.resolve({
          stdout: JSON.stringify({
            success: true,
            running: true,
            component: 'tachyon',
            action: 'install',
            message: 'Updating...',
            job_id: 'job-cross',
          }),
          stderr: '',
          code: 0,
        });
      }

      if (args[0] === 'show_version') {
        showVersionCalls++;
        return Promise.resolve({
          stdout: showVersionCalls === 1 ? '2.0.0-rc.6\n' : '2.0.0-rc.7\n',
          stderr: '',
          code: 0,
        });
      }

      return Promise.resolve({
        stdout: '',
        stderr: 'Unexpected command',
        code: 1,
      });
    });

    const responsePromise = TachyonShellMethods.waitComponentActionJob(
      'job-cross',
      'tachyon',
      'install',
      '2.0.0-rc.7',
    );

    // Confirm without waiting for the 120s hard timeout.
    await vi.advanceTimersByTimeAsync(10000);

    await expect(responsePromise).resolves.toEqual({
      success: true,
      data: {
        success: true,
        component: 'tachyon',
        action: 'install',
        message: 'Tachyon has been installed',
        current_version: '2.0.0-rc.7',
        latest_version: '2.0.0-rc.7',
        changed: true,
        status: 'latest',
      },
    });
    expect(mocks.fsRead).toHaveBeenCalledWith(
      '/var/run/tachyon/component-actions/job-cross.json',
    );
  });

  it('componentActionLog uses a short 8s RPC timeout so log polling recovers quickly across restarts', async () => {
    mocks.executeShellCommand.mockResolvedValue({
      stdout: JSON.stringify({
        success: true,
        log: 'tail line\n',
        offset: 22,
      }),
      stderr: '',
      code: 0,
    });

    const res = await TachyonShellMethods.componentActionLog('job-log', 12);
    expect(mocks.executeShellCommand).toHaveBeenCalledWith({
      command: '/usr/bin/tachyon',
      args: ['component_action_log', 'job-log', '12'],
      timeout: 8000,
    });
    expect(res).toEqual({
      success: true,
      data: {
        success: true,
        log: 'tail line\n',
        offset: 22,
      },
    });
  });
});
