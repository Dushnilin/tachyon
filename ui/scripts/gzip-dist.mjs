import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const targetDir = process.argv[2] || 'dist';
const absRoot = path.resolve(targetDir);
const isLight = targetDir.includes('light');
const budgetBytes = (isLight ? 120 : 250) * 1024;
const compressibleExts = new Set(['.js', '.css', '.html', '.svg', '.json']);
const forbiddenLightChunks = ['servers', 'parental', 'diagnostic', 'studio'];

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

let totalRaw = 0;
let totalGzip = 0;

for (const file of files.sort()) {
  const ext = path.extname(file).toLowerCase();
  const rel = path.relative(absRoot, file).replace(/\\/g, '/');
  const raw = fs.readFileSync(file);
  totalRaw += raw.length;
  if (compressibleExts.has(ext)) {
    const gz = zlib.gzipSync(raw, { level: 9 });
    fs.writeFileSync(`${file}.gz`, gz);
    totalGzip += gz.length;
    console.log(
      `  ${rel.padEnd(44)} ${(raw.length / 1024).toFixed(1).padStart(7)} KB  ->  ${(gz.length / 1024).toFixed(1).padStart(6)} KB gz`,
    );
  } else {
    totalGzip += raw.length;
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
  `Total (${targetDir}): ${(totalRaw / 1024).toFixed(1)} KB raw / ${(totalGzip / 1024).toFixed(1)} KB gz (budget ${(budgetBytes / 1024).toFixed(0)} KB gz)`,
);

if (totalGzip > budgetBytes) {
  console.error(
    `ERROR: gzip budget exceeded for ${targetDir}: ${totalGzip} > ${budgetBytes} bytes`,
  );
  process.exit(1);
}
