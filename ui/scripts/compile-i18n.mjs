import fs from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const uiRoot = path.resolve(__dirname, '..');
const srcDir = path.join(uiRoot, 'src');
const poPath = path.join(uiRoot, 'locales', 'tachyon.ru.po');

const args = process.argv.slice(2);
let mode = (process.env.TACHYON_EDITION || 'full').toLowerCase() === 'light' ? 'light' : 'full';
let outRuPath = path.join(uiRoot, 'public', 'i18n', 'ru.json');

for (let i = 0; i < args.length; i++) {
  if (args[i] === '--mode' && args[i + 1]) {
    mode = args[i + 1].toLowerCase() === 'light' ? 'light' : 'full';
    i++;
  } else if (args[i].startsWith('--mode=')) {
    mode = args[i].slice(7).toLowerCase() === 'light' ? 'light' : 'full';
  } else if (args[i] === '--out' && args[i + 1]) {
    outRuPath = path.resolve(uiRoot, args[i + 1]);
    i++;
  } else if (args[i].startsWith('--out=')) {
    outRuPath = path.resolve(uiRoot, args[i].slice(6));
  }
}

const outDir = path.dirname(outRuPath);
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

function unescapeJsString(raw, quote) {
  let out = '';
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i];
    if (ch === '\\' && i + 1 < raw.length) {
      const next = raw[++i];
      if (next === 'n') out += '\n';
      else if (next === 'r') out += '\r';
      else if (next === 't') out += '\t';
      else if (next === '\\') out += '\\';
      else if (next === quote) out += quote;
      else out += next;
    } else {
      out += ch;
    }
  }
  return out;
}

function stripFullOnlyBlocks(code) {
  return code
    .replace(
      /\{\s*\/\*\s*@tachyon-full-only:start\s*\*\/\s*\}[\s\S]*?\{\s*\/\*\s*@tachyon-full-only:end\s*\*\/\s*\}/g,
      '',
    )
    .replace(
      /\/\*\s*@tachyon-full-only:start\s*\*\/[\s\S]*?\/\*\s*@tachyon-full-only:end\s*\*\//g,
      '',
    )
    .replace(
      /\/\/\s*@tachyon-full-only:start[^\n]*\n[\s\S]*?\/\/\s*@tachyon-full-only:end[^\n]*/g,
      '',
    );
}

async function walkSourceFiles(dir) {
  const files = [];
  const entries = await fs.readdir(dir, { withFileTypes: true }).catch(() => []);
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      files.push(...(await walkSourceFiles(full)));
    } else if (
      entry.isFile() &&
      /\.(ts|tsx)$/.test(entry.name) &&
      !/\.test\.(ts|tsx)$/.test(entry.name)
    ) {
      files.push(full);
    }
  }
  return files;
}

async function collectUsedKeys() {
  const used = new Set();
  const files = await walkSourceFiles(srcDir);
  const callRe = /(?:^|[^A-Za-z0-9_$])(?:t|_)\(\s*(?:'((?:\\.|[^'\\])*)'|"((?:\\.|[^"\\])*)")/g;
  for (const file of files) {
    let content = await fs.readFile(file, 'utf8');
    if (mode === 'light' && content.includes('@tachyon-full-only:start')) {
      content = stripFullOnlyBlocks(content);
    }
    callRe.lastIndex = 0;
    let m;
    while ((m = callRe.exec(content)) !== null) {
      if (m[1] !== undefined) used.add(unescapeJsString(m[1], "'"));
      else if (m[2] !== undefined) used.add(unescapeJsString(m[2], '"'));
    }
  }
  return used;
}

async function compile() {
  const usedKeys = await collectUsedKeys();
  const fullPoMap = {};
  const raw = await fs.readFile(poPath, 'utf8').catch(() => '');
  if (raw) {
    let curId = null;
    let curStr = null;
    let parseMode = null;

    const flush = () => {
      if (curId !== null && curStr !== null && curId !== '' && curStr !== '') {
        fullPoMap[curId] = curStr;
      }
      curId = null;
      curStr = null;
      parseMode = null;
    };

    for (const rawLine of raw.split(/\r?\n/)) {
      const line = rawLine.trim();
      if (!line || line.startsWith('#')) {
        if (!line) flush();
        continue;
      }
      if (line.startsWith('msgid ')) {
        if (parseMode === 'msgstr') flush();
        curId = unquotePo(line.slice(6));
        curStr = '';
        parseMode = 'msgid';
      } else if (line.startsWith('msgstr ')) {
        curStr = unquotePo(line.slice(7));
        parseMode = 'msgstr';
      } else if (line.startsWith('"')) {
        const part = unquotePo(line);
        if (parseMode === 'msgid' && curId !== null) curId += part;
        else if (parseMode === 'msgstr' && curStr !== null) curStr += part;
      }
    }
    flush();
  } else {
    console.warn(`Missing ${poPath}, skipping PO compile`);
  }

  const ruMap = {};
  for (const key of usedKeys) {
    if (Object.prototype.hasOwnProperty.call(fullPoMap, key)) {
      ruMap[key] = fullPoMap[key];
    }
  }

  await fs.mkdir(outDir, { recursive: true });
  await fs.rm(oldEnPath, { force: true }).catch(() => null);
  const ruJson = JSON.stringify(ruMap);
  await fs.writeFile(outRuPath, ruJson, 'utf8');
  console.log(
    `Compiled ${Object.keys(ruMap).length} / ${Object.keys(fullPoMap).length} RU strings (${mode}, scanned ${usedKeys.size} keys) -> ${path.relative(uiRoot, outRuPath)} (${(ruJson.length / 1024).toFixed(2)} KB raw)`,
  );
}

compile();
