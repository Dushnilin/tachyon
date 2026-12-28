import fs from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const uiRoot = path.resolve(__dirname, '..');
const stalePublicRuPath = path.join(uiRoot, 'public', 'i18n', 'ru.json');

async function cleanStalePublicDict() {
  await fs.rm(stalePublicRuPath, { force: true }).catch(() => null);
  console.log('RU strings are extracted by the Vite AST plugin during build -> i18n/ru.json');
}

cleanStalePublicDict();
