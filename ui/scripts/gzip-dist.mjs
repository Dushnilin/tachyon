import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const targetDir = process.argv[2] || 'dist';
const absRoot = path.resolve(targetDir);
const isLight = targetDir.includes('light');
// Separate budget for app bundle (JS + CSS + HTML) vs lazy static assets (fonts + i18n)
const appBudgetBytes = (isLight ? 960 : 1100) * 1024;
const compressibleExts = new Set(['.js', '.css', '.html', '.svg', '.json']);
const forbiddenLightChunks = ['servers', 'parental', 'studio'];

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
  }

  if (isLight && rel.startsWith('assets/') && ext === '.js') {
    const base = path.basename(rel).toLowerCase();
    for (const marker of forbiddenLightChunks) {
      if (base.startsWith(`${marker}-`) || base.includes(`/${marker}-`)) {
        console.error(`ERROR: full-only chunk leaked into light build: ${rel}`);
        process.exit(1);
      }
    }
  }
}

console.log(
  `App (${targetDir}): ${(appRaw / 1024).toFixed(1)} KB raw / ${(appGzip / 1024).toFixed(1)} KB gz (budget ${(appBudgetBytes / 1024).toFixed(0)} KB gz)`,
);
console.log(
  `Static assets (${targetDir}): ${(assetRaw / 1024).toFixed(1)} KB raw / ${(assetGzip / 1024).toFixed(1)} KB gz`,
);
console.log(
  `Grand total (${targetDir}): ${((appRaw + assetRaw) / 1024).toFixed(1)} KB raw / ${((appGzip + assetGzip) / 1024).toFixed(1)} KB gz`,
);

if (appGzip > appBudgetBytes) {
  console.error(
    `ERROR: app gzip budget exceeded for ${targetDir}: ${appGzip} > ${appBudgetBytes} bytes`,
  );
  process.exit(1);
}
