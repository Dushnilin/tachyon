import fs from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const uiRoot = path.resolve(__dirname, '..');
const poPath = path.join(uiRoot, 'locales', 'tachyon.ru.po');
const outDir = path.join(uiRoot, 'public', 'i18n');
const outRuPath = path.join(outDir, 'ru.json');
const oldEnPath = path.join(outDir, 'en.json');

function unquotePo(raw) {
  const s = raw.trim();
  if (!s.startsWith('"') || !s.endsWith('"')) return '';
  try {
    return JSON.parse(s);
  } catch {
    return s
      .slice(1, -1)
      .replace(/\\n/g, '\n')
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, '\\');
  }
}

async function compile() {
  const ruMap = {};
  const raw = await fs.readFile(poPath, 'utf8').catch(() => '');
  if (raw) {
    let curId = null;
    let curStr = null;
    let mode = null;

    const flush = () => {
      if (curId !== null && curStr !== null && curId !== '' && curStr !== '') {
        ruMap[curId] = curStr;
      }
      curId = null;
      curStr = null;
      mode = null;
    };

    for (const rawLine of raw.split(/\r?\n/)) {
      const line = rawLine.trim();
      if (!line || line.startsWith('#')) {
        if (!line) flush();
        continue;
      }
      if (line.startsWith('msgid ')) {
        if (mode === 'msgstr') flush();
        curId = unquotePo(line.slice(6));
        curStr = '';
        mode = 'msgid';
      } else if (line.startsWith('msgstr ')) {
        curStr = unquotePo(line.slice(7));
        mode = 'msgstr';
      } else if (line.startsWith('"')) {
        const part = unquotePo(line);
        if (mode === 'msgid' && curId !== null) curId += part;
        else if (mode === 'msgstr' && curStr !== null) curStr += part;
      }
    }
    flush();
  } else {
    console.warn(`Missing ${poPath}, skipping PO compile`);
  }

  await fs.mkdir(outDir, { recursive: true });
  await fs.rm(oldEnPath, { force: true }).catch(() => null);
  const ruJson = JSON.stringify(ruMap);
  await fs.writeFile(outRuPath, ruJson, 'utf8');
  console.log(
    `Compiled ${Object.keys(ruMap).length} RU strings -> ${path.relative(uiRoot, outRuPath)} (${(ruJson.length / 1024).toFixed(1)} KB raw)`,
  );
}

compile();
