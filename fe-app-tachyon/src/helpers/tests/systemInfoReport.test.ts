import { describe, expect, it } from 'vitest';
import { formatSystemInfoReport } from '../systemInfoReport';

describe('formatSystemInfoReport', () => {
  it('formats system info rows into compact bugreport lines without empty brackets', () => {
    const report = formatSystemInfoReport([
      {
        key: 'Tachyon',
        value: '2.0.3-beta.3 (abc1234)',
        tag: { label: 'active' },
        subvalue: 'PID 123 · 14.2 MB · 2h',
      },
      {
        key: 'Tachyon Core',
        value: '0.7.6-beta.1',
        tag: { label: 'active' },
      },
      {
        key: 'Device',
        value: 'Xiaomi AX3000T',
        subvalue: 'aarch64',
      },
      {
        key: 'Empty',
        value: '',
      },
    ]);

    expect(report).toBe(
      [
        'Tachyon: 2.0.3-beta.3 (abc1234) (active) [PID 123 · 14.2 MB · 2h]',
        'Tachyon Core: 0.7.6-beta.1 (active)',
        'Device: Xiaomi AX3000T [aarch64]',
      ].join('\n'),
    );
  });
});
