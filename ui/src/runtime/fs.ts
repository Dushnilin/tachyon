/* eslint-disable @typescript-eslint/no-explicit-any */

export interface FsExecResult {
  code: number;
  stdout: string;
  stderr: string;
}

export interface FsStatEntry {
  name: string;
  type: string;
  size: number;
  mtime: number;
}

function makeNotFoundError(path: string): Error {
  const err = new Error(`NotFoundError: ${path}`);
  err.name = 'NotFoundError';
  return err;
}

async function postJson(url: string, payload: Record<string, any>): Promise<Response> {
  return fetch(url, {
    method: 'POST',
    credentials: 'same-origin',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
}

export const fs = {
  async exec(command: string, args: string[] = []): Promise<FsExecResult> {
    const res = await postJson('/api/ui/exec', {
      command: String(command || ''),
      args: Array.isArray(args) ? args.map((a) => String(a)) : [],
    });
    const data = await res.json().catch(() => null);
    if (!data || typeof data !== 'object') {
      return { code: res.ok ? 0 : 1, stdout: '', stderr: `HTTP ${res.status}` };
    }
    return {
      code: typeof data.code === 'number' ? data.code : res.ok ? 0 : 1,
      stdout: typeof data.stdout === 'string' ? data.stdout : '',
      stderr: typeof data.stderr === 'string' ? data.stderr : '',
    };
  },

  async exec_direct(
    command: string,
    args: string[] = [],
    type?: 'text' | 'json',
  ): Promise<any> {
    const out = await fs.exec(command, args);
    const text = out.stdout || '';
    if (type === 'json') {
      return text.trim() ? JSON.parse(text) : null;
    }
    return text;
  },

  async read(path: string): Promise<string> {
    const res = await postJson('/api/ui/fs', { op: 'read', path });
    if (res.status === 404) {
      throw makeNotFoundError(path);
    }
    const data = await res.json().catch(() => null);
    if (!res.ok || !data?.ok) {
      throw new Error(data?.error || `Failed to read ${path}`);
    }
    return String(data.content ?? '');
  },

  async read_direct(path: string, type?: 'text' | 'json'): Promise<any> {
    const text = await fs.read(path);
    if (type === 'json') {
      return text.trim() ? JSON.parse(text) : null;
    }
    return text;
  },

  async trimmed(path: string): Promise<string> {
    const text = await fs.read(path);
    return text.trim();
  },

  async stat(path: string): Promise<FsStatEntry> {
    const res = await postJson('/api/ui/fs', { op: 'stat', path });
    if (res.status === 404) {
      throw makeNotFoundError(path);
    }
    const data = await res.json().catch(() => null);
    if (!res.ok || !data?.ok || !data.stat) {
      throw makeNotFoundError(path);
    }
    return data.stat as FsStatEntry;
  },

  async list(path: string): Promise<FsStatEntry[]> {
    const res = await postJson('/api/ui/fs', { op: 'list', path });
    if (res.status === 404) {
      return [];
    }
    const data = await res.json().catch(() => null);
    if (!res.ok || !data?.ok) {
      return [];
    }
    return Array.isArray(data.entries) ? (data.entries as FsStatEntry[]) : [];
  },

  async write(path: string, content: string): Promise<number> {
    const res = await postJson('/api/ui/fs', {
      op: 'write',
      path,
      content: String(content ?? ''),
    });
    const data = await res.json().catch(() => null);
    if (!res.ok || !data?.ok) {
      throw new Error(data?.error || `Failed to write ${path}`);
    }
    return 0;
  },

  async remove(path: string): Promise<number> {
    const res = await postJson('/api/ui/fs', { op: 'remove', path });
    if (res.status === 404) return 0;
    const data = await res.json().catch(() => null);
    if (!res.ok || !data?.ok) {
      throw new Error(data?.error || `Failed to remove ${path}`);
    }
    return 0;
  },
};
