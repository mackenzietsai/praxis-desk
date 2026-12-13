// WebUI shim replacing @tauri-apps/* APIs when running in browser mode.

const eventListeners = new Map<string, Set<(event: { event: string; payload: unknown }) => void>>();
let sseStarted = false;

function apiUrl(path: string): string {
  if (typeof window !== 'undefined') {
    const m = window.location.pathname.match(/^(\/harness\/[^/]+)/);
    if (m) return `${m[1]}${path}`;
  }
  return path;
}

function ensureSse() {
  if (sseStarted || typeof window === 'undefined' || typeof EventSource === 'undefined') return;
  sseStarted = true;
  try {
    const es = new EventSource(apiUrl('/api/events'));
    es.addEventListener('md-changed', (ev: MessageEvent) => {
      let payload: unknown = {};
      try {
        payload = JSON.parse(ev.data || '{}');
      } catch {
        payload = {};
      }
      const cbs = eventListeners.get('md-changed');
      if (cbs) {
        for (const cb of cbs) cb({ event: 'md-changed', payload });
      }
      // Also notify generic workspace refresh listeners
      window.dispatchEvent(new CustomEvent('td-md-changed', { detail: payload }));
    });
  } catch {
    // Ignore SSE failures in restricted environments
  }
}

export async function invoke<T = unknown>(
  cmd: string,
  args?: unknown,
  _options?: { headers?: Record<string, string> }
): Promise<T> {
  const res = await fetch(apiUrl(`/api/rpc/${encodeURIComponent(cmd)}`), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(args ?? {}),
  });
  if (!res.ok) {
    let msg = `RPC ${cmd} failed (${res.status})`;
    try {
      const data = await res.json();
      if (data?.error) msg = String(data.error);
    } catch {
      // ignore
    }
    throw new Error(msg);
  }
  const text = await res.text();
  if (!text) return undefined as T;
  return JSON.parse(text) as T;
}

export function convertFileSrc(filePath: string): string {
  const name = filePath.split('/').pop() || filePath;
  return apiUrl(`/api/files/${encodeURIComponent(name)}`);
}

export async function listen<T = unknown>(
  event: string,
  handler: (event: { event: string; payload: T }) => void
): Promise<() => void> {
  ensureSse();
  let set = eventListeners.get(event);
  if (!set) {
    set = new Set();
    eventListeners.set(event, set);
  }
  const wrapped = handler as (event: { event: string; payload: unknown }) => void;
  set.add(wrapped);
  return () => {
    set?.delete(wrapped);
  };
}

export async function emit(_event: string, _payload?: unknown): Promise<void> {
  return;
}

const noopUnlisten = async () => () => {};

const fakeWindow = {
  label: 'main',
  isFullscreen: async () => false,
  setFullscreen: async () => {},
  isMaximized: async () => false,
  minimize: async () => {},
  unminimize: async () => {},
  toggleMaximize: async () => {},
  maximize: async () => {},
  unmaximize: async () => {},
  close: async () => {},
  show: async () => {},
  hide: async () => {},
  setFocus: async () => {},
  setTheme: async () => {},
  setBackgroundColor: async () => {},
  setTitle: async (t: string) => {
    if (typeof document !== 'undefined') document.title = t;
  },
  startDragging: async () => {},
  onResized: noopUnlisten,
  onFocusChanged: noopUnlisten,
  onCloseRequested: noopUnlisten,
  onDragDropEvent: noopUnlisten,
  onMoved: noopUnlisten,
  setZoom: async () => {},
  listen,
  emit,
};

export function getCurrentWindow() {
  return fakeWindow;
}

export function getCurrentWebviewWindow() {
  return fakeWindow;
}

export function getCurrentWebview() {
  return fakeWindow;
}

export async function openUrl(url: string): Promise<void> {
  if (typeof window !== 'undefined') {
    window.open(url, '_blank', 'noopener,noreferrer');
  }
}

export async function open(opts?: { directory?: boolean; title?: string }): Promise<string | string[] | null> {
  if (typeof window === 'undefined' || typeof document === 'undefined') return null;
  if (opts?.directory) {
    const entered = window.prompt(opts.title || 'Enter folder path on server:');
    return entered && entered.trim() ? entered.trim() : null;
  }
  return await new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.zip,application/zip';
    input.style.display = 'none';
    let settled = false;
    const finish = (val: string | null) => {
      if (settled) return;
      settled = true;
      input.remove();
      resolve(val);
    };
    input.addEventListener('change', async () => {
      const file = input.files?.[0];
      if (!file) return finish(null);
      try {
        const res = await fetch(apiUrl('/api/import/upload'), {
          method: 'POST',
          headers: { 'Content-Type': 'application/octet-stream' },
          body: file,
        });
        if (!res.ok) return finish(null);
        const data = (await res.json()) as { path?: string };
        finish(data?.path || null);
      } catch {
        finish(null);
      }
    });
    window.addEventListener('focus', () => setTimeout(() => { if (!input.files?.length) finish(null); }, 400), { once: true });
    document.body.appendChild(input);
    input.click();
  });
}

export async function save(_opts?: unknown): Promise<string | null> {
  return null;
}

export async function message(msg: string): Promise<void> {
  if (typeof window !== 'undefined') window.alert(msg);
}

export async function confirm(msg: string): Promise<boolean> {
  return typeof window !== 'undefined' ? window.confirm(msg) : false;
}

export async function relaunch(): Promise<void> {
  if (typeof window !== 'undefined') window.location.reload();
}

export async function exit(): Promise<void> {
  return;
}

export async function check(): Promise<null> {
  return null;
}
