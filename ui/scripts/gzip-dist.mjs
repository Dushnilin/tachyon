import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const targetDir = process.argv[2] || 'dist';
const absRoot = path.resolve(targetDir);
const isLight = targetDir.includes('light');
// Temporary seasonal holiday easter eggs budget; restore to 495/625 (full) and 390/505 (light) after holidays
const appBudgetBytes = (isLight ? 422 : 532) * 1024;
const flashBudgetBytes = (isLight ? 544 : 667) * 1024;
const startupBudgetBytes = 112 * 1024;
const compressibleExts = new Set(['.js', '.css', '.html', '.svg', '.json']);
const forbiddenLightChunks = [
  'servers',
  'profiles',
  'schedules',
  'guestmode',
  'telegram',
  'warpautowizardpanel',
  'inboundwizardsteps',
  'strategyfuzzermodal',
  'fuzzerextratabs',
  'fuzzerpathinspectortab',
  'aidoctormodal',
  'aichatmodal',
  'servicewidgets',
  'parental',
  'ai-doctor',
];
const forbiddenLightApiMarkers = [
  '/api/servers/',
  '/api/profiles/',
  '/api/schedules/',
  '/api/guest-mode/',
  '/api/telegram/',
  '/api/stream/',
  '/api/tv-skip/',
  '/api/smart-detect/',
  '/api/warp-auto/',
  '/api/diagnostics/ai-doctor',
  '/api/diagnostics/ai-chat',
  '/api/diagnostics/fuzzer',
  '/api/fuzzer/',
];

if (!fs.existsSync(absRoot)) {
  console.error(`Build output directory not found: ${absRoot}`);
  process.exit(1);
}

const files = [];
const walk = (dir) => {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walk(full);
    } else if (entry.isFile() && !entry.name.endsWith('.gz')) {
      files.push(full);
    }
  }
};
walk(absRoot);

let appRaw = 0;
let appGzip = 0;
let assetRaw = 0;
let assetGzip = 0;
let extraFlashBytes = 0;
let startupGzip = 0;
let ruDictChecked = false;
const startupFiles = [];

for (const file of files.sort()) {
  const ext = path.extname(file).toLowerCase();
  const rel = path.relative(absRoot, file).replace(/\\/g, '/');
  const raw = fs.readFileSync(file);
  const isStaticData = rel.startsWith('fonts/') || rel.startsWith('i18n/');

  let gzLen = raw.length;
  if (compressibleExts.has(ext)) {
    const gz = zlib.gzipSync(raw, { level: 9 });
    fs.writeFileSync(`${file}.gz`, gz);
    gzLen = gz.length;
    console.log(
      `  ${rel.padEnd(46)} ${(raw.length / 1024).toFixed(1).padStart(7)} KB  ->  ${(gzLen / 1024).toFixed(1).padStart(6)} KB gz`,
    );
  } else {
    console.log(`  ${rel.padEnd(46)} ${(raw.length / 1024).toFixed(1).padStart(7)} KB (binary)`);
  }

  if (isStaticData) {
    assetRaw += raw.length;
    assetGzip += gzLen;
  } else {
    appRaw += raw.length;
    appGzip += gzLen;
    if (rel === 'index.html') {
      extraFlashBytes += raw.length;
    }
  }

  if (!isLight && rel.startsWith('assets/') && (ext === '.js' || ext === '.css')) {
    const base = path.basename(rel);
    if (base.startsWith('index-') || base.startsWith('DashboardView-')) {
      startupGzip += gzLen;
      startupFiles.push(`${rel} (${(gzLen / 1024).toFixed(1)} KB gz)`);
    }
  }

  if (rel === 'i18n/ru.json') {
    const text = raw.toString('utf8');
    let parsed;
    try {
      parsed = JSON.parse(text);
    } catch {
      console.error(`ERROR: invalid JSON in ${rel}`);
      process.exit(1);
    }
    if (!Array.isArray(parsed) || parsed.length === 0 || !parsed.every((v) => typeof v === 'string')) {
      console.error(`ERROR: ${rel} must be a non-empty JSON string array`);
      process.exit(1);
    }
    if (isLight) {
      for (const apiMarker of forbiddenLightApiMarkers) {
        if (text.includes(apiMarker)) {
          console.error(`ERROR: full-only API marker "${apiMarker}" leaked into light build: ${rel}`);
          process.exit(1);
        }
      }
    }
    ruDictChecked = true;
    console.log(
      `RU dictionary (${targetDir}): ${parsed.length} strings, ${(raw.length / 1024).toFixed(1)} KB raw / ${(gzLen / 1024).toFixed(1)} KB gz`,
    );
  }

  if (isLight && rel.startsWith('assets/') && ext === '.js') {
    const base = path.basename(rel).toLowerCase();
    for (const marker of forbiddenLightChunks) {
      if (base.startsWith(`${marker}-`) || base.includes(`/${marker}-`)) {
        console.error(`ERROR: full-only chunk leaked into light build: ${rel}`);
        process.exit(1);
      }
    }
    const text = raw.toString('utf8');
    for (const apiMarker of forbiddenLightApiMarkers) {
      if (text.includes(apiMarker)) {
        console.error(`ERROR: full-only API marker "${apiMarker}" leaked into light build: ${rel}`);
        process.exit(1);
      }
    }
  }
}

if (!ruDictChecked) {
  console.error(`ERROR: missing i18n/ru.json in ${targetDir}`);
  process.exit(1);
}

const flashTotalBytes = appGzip + assetGzip + extraFlashBytes;
console.log(
  `App (${targetDir}): ${(appRaw / 1024).toFixed(1)} KB raw / ${(appGzip / 1024).toFixed(1)} KB gz (budget ${(appBudgetBytes / 1024).toFixed(0)} KB gz)`,
);
console.log(
  `Static assets (${targetDir}): ${(assetRaw / 1024).toFixed(1)} KB raw / ${(assetGzip / 1024).toFixed(1)} KB gz`,
);
console.log(
  `Flash total (${targetDir}): ${(flashTotalBytes / 1024).toFixed(1)} KB (incl. ${extraFlashBytes} B raw index.html, budget ${(flashBudgetBytes / 1024).toFixed(0)} KB)`,
);
if (!isLight) {
  console.log(
    `Startup (${targetDir}): ${(startupGzip / 1024).toFixed(1)} KB gz (budget ${(startupBudgetBytes / 1024).toFixed(0)} KB gz) [${startupFiles.join(', ')}]`,
  );
}

if (appGzip > appBudgetBytes) {
  console.error(
    `ERROR: app gzip budget exceeded for ${targetDir}: ${appGzip} > ${appBudgetBytes} bytes`,
  );
  process.exit(1);
}

if (flashTotalBytes > flashBudgetBytes) {
  console.error(
    `ERROR: flash budget exceeded for ${targetDir}: ${flashTotalBytes} > ${flashBudgetBytes} bytes`,
  );
  process.exit(1);
}

if (!isLight && startupGzip > startupBudgetBytes) {
  console.error(
    `ERROR: startup chunk gzip budget exceeded for ${targetDir}: ${startupGzip} > ${startupBudgetBytes} bytes`,
  );
  process.exit(1);
}
