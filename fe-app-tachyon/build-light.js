import { execFileSync } from 'node:child_process';

const env = {
  ...process.env,
  TACHYON_EDITION: 'light',
};

const run = (cmd, args) => {
  execFileSync(cmd, args, {
    stdio: 'inherit',
    env,
    shell: process.platform === 'win32',
  });
};

run('npx', ['tsc', '--noEmit']);
run('npx', ['tsup', 'src/main.ts']);
run('node', ['--no-warnings', 'build-views.js']);
