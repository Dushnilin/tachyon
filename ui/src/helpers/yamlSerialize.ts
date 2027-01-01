function isPlainObject(v: unknown): v is Record<string, unknown> {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

const YAML_SAFE_KEY_RE = /^[A-Za-z_][A-Za-z0-9_.-]*$/;
const YAML_RESERVED_RE = /^(true|false|null|~|yes|no|on|off)$/i;
const YAML_NUM_RE = /^-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?$/;

function formatYamlKey(key: string): string {
  return YAML_SAFE_KEY_RE.test(key) && !YAML_RESERVED_RE.test(key) ? key : JSON.stringify(key);
}

function formatYamlScalar(value: unknown): string {
  if (value === null || value === undefined) return 'null';
  if (typeof value === 'boolean') return value ? 'true' : 'false';
  if (typeof value === 'number') return Number.isFinite(value) ? String(value) : 'null';
  const s = String(value);
  if (s === '') return '""';
  if (
    s.includes('\n') ||
    s.includes('\r') ||
    s.includes(':') ||
    s.includes('#') ||
    s.includes('"') ||
    s.includes("'") ||
    s.startsWith(' ') ||
    s.endsWith(' ') ||
    s.startsWith('-') ||
    s.startsWith('[') ||
    s.startsWith('{') ||
    s.startsWith('*') ||
    s.startsWith('&') ||
    s.startsWith('!') ||
    s.startsWith('%') ||
    s.startsWith('@') ||
    s.startsWith('|') ||
    s.startsWith('>') ||
    YAML_RESERVED_RE.test(s) ||
    YAML_NUM_RE.test(s)
  ) {
    return JSON.stringify(s);
  }
  return s;
}

function emitYaml(value: unknown, indent: number): string {
  const pad = ' '.repeat(indent);
  if (Array.isArray(value)) {
    if (value.length === 0) return '[]';
    return value
      .map((item) => {
        if (isPlainObject(item)) {
          const entries = Object.entries(item);
          if (entries.length === 0) return `${pad}- {}`;
          const inner = emitYaml(item, indent + 2);
          const stripped = inner.slice(indent + 2);
          return `${pad}- ${stripped}`;
        }
        if (Array.isArray(item)) {
          if (item.length === 0) return `${pad}- []`;
          return `${pad}-\n${emitYaml(item, indent + 2)}`;
        }
        return `${pad}- ${formatYamlScalar(item)}`;
      })
      .join('\n');
  }
  if (isPlainObject(value)) {
    const entries = Object.entries(value).filter(([, v]) => v !== undefined);
    if (entries.length === 0) return '{}';
    return entries
      .map(([k, v]) => {
        const key = formatYamlKey(k);
        if (isPlainObject(v)) {
          const subEntries = Object.entries(v).filter(([, sv]) => sv !== undefined);
          if (subEntries.length === 0) return `${pad}${key}: {}`;
          return `${pad}${key}:\n${emitYaml(v, indent + 2)}`;
        }
        if (Array.isArray(v)) {
          if (v.length === 0) return `${pad}${key}: []`;
          return `${pad}${key}:\n${emitYaml(v, indent + 2)}`;
        }
        return `${pad}${key}: ${formatYamlScalar(v)}`;
      })
      .join('\n');
  }
  return `${pad}${formatYamlScalar(value)}`;
}

export function toYaml(value: unknown): string {
  return `${emitYaml(value, 0)}\n`;
}

function parseYamlScalar(raw: string): unknown {
  const s = raw.trim();
  if (s === '' || s === 'null' || s === '~') return null;
  if (s === 'true') return true;
  if (s === 'false') return false;
  if (s === '{}') return {};
  if (s === '[]') return [];
  if (s.startsWith('"') && s.endsWith('"')) {
    try {
      return JSON.parse(s);
    } catch {
      return s.slice(1, -1);
    }
  }
  if (s.startsWith("'") && s.endsWith("'")) {
    return s.slice(1, -1).replace(/''/g, "'");
  }
  if (YAML_NUM_RE.test(s)) return Number(s);
  return s;
}

export function parseYamlOrJsonObject(raw: string): Record<string, unknown> | null {
  const text = raw.trim();
  if (!text) return null;
  if (text.startsWith('{')) {
    try {
      const parsed: unknown = JSON.parse(text);
      return isPlainObject(parsed) ? parsed : null;
    } catch {
      return null;
    }
  }
  const root: Record<string, unknown> = {};
  const stack: Array<{ indent: number; obj: Record<string, unknown> }> = [
    { indent: -1, obj: root },
  ];
  for (const rawLine of text.split(/\r?\n/)) {
    const trimmed = rawLine.trim();
    if (!trimmed || trimmed.startsWith('#') || trimmed === '---' || trimmed === '...') continue;
    const indent = rawLine.length - rawLine.trimStart().length;
    const colonIdx = trimmed.indexOf(':');
    if (colonIdx <= 0) continue;
    while (stack.length > 1 && stack[stack.length - 1].indent >= indent) {
      stack.pop();
    }
    const rawKey = trimmed.slice(0, colonIdx).trim();
    const key =
      (rawKey.startsWith('"') && rawKey.endsWith('"')) ||
      (rawKey.startsWith("'") && rawKey.endsWith("'"))
        ? String(parseYamlScalar(rawKey))
        : rawKey;
    const rest = trimmed.slice(colonIdx + 1).trim();
    const parent = stack[stack.length - 1].obj;
    if (rest === '') {
      const child: Record<string, unknown> = {};
      parent[key] = child;
      stack.push({ indent, obj: child });
    } else {
      parent[key] = parseYamlScalar(rest);
    }
  }
  return Object.keys(root).length > 0 ? root : null;
}
