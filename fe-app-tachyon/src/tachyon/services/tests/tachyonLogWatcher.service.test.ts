import { beforeEach, describe, expect, it } from 'vitest';

import { TachyonLogWatcher } from '../tachyonLogWatcher.service';

describe('TachyonLogWatcher', () => {
  const watcher = TachyonLogWatcher.getInstance();
  let rawLogs = '';
  let seenLines: string[] = [];

  beforeEach(() => {
    watcher.stop();
    watcher.reset();
    rawLogs = '';
    seenLines = [];
  });

  it('emits the initial logread snapshot', async () => {
    watcher.init(() => rawLogs, {
      onNewLog: (line) => seenLines.push(line),
    });

    rawLogs = 'old info\nold error';
    await watcher.checkOnce();

    expect(seenLines).toEqual(['old info', 'old error']);
  });

  it('does not emit the same log line twice', async () => {
    watcher.init(() => rawLogs, {
      onNewLog: (line) => seenLines.push(line),
    });

    rawLogs = 'line 1\nline 2';
    await watcher.checkOnce();
    await watcher.checkOnce();

    rawLogs = 'line 1\nline 2\nline 3';
    await watcher.checkOnce();

    expect(seenLines).toEqual(['line 1', 'line 2', 'line 3']);
  });

  it('forgets old tracked lines only after the tracked window is exceeded', async () => {
    watcher.init(() => rawLogs, {
      maxTrackedLines: 3,
      onNewLog: (line) => seenLines.push(line),
    });

    rawLogs = 'line 1\nline 2\nline 3';
    await watcher.checkOnce();

    rawLogs = 'line 1\nline 2\nline 3\nline 4';
    await watcher.checkOnce();

    rawLogs = 'line 1\nline 2\nline 3\nline 4\nline 5';
    await watcher.checkOnce();

    expect(seenLines).toEqual([
      'line 1',
      'line 2',
      'line 3',
      'line 4',
      'line 5',
    ]);
  });

  it('skips initial logread replay when skipInitialEmit is enabled and emits subsequent lines', async () => {
    watcher.init(() => rawLogs, {
      skipInitialEmit: true,
      onNewLog: (line) => seenLines.push(line),
    });

    rawLogs = 'old error 1\nold error 2';
    await watcher.checkOnce();
    expect(seenLines).toEqual([]);

    rawLogs = 'old error 1\nold error 2\nfresh error 3';
    await watcher.checkOnce();
    expect(seenLines).toEqual(['fresh error 3']);
  });
});
