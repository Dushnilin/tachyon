export interface DiagnosticCheckCardModel {
  id: string;
  label: string;
  status: 'ok' | 'warn' | 'error' | 'idle';
  detail: string;
  quickFix?: {
    id: string;
    label: string;
    riskTier?: string;
  };
  items: Array<{
    key: string;
    value?: string;
    state: 'ok' | 'warn' | 'error' | 'info';
    quickFixId?: string;
    quickFixLabel?: string;
  }>;
}

export interface DiagnosticsModalOptions {
  checks: DiagnosticCheckCardModel[];
  running?: boolean;
  onRunChecks: () => Promise<void> | void;
  onOpenDoctor?: () => void;
  onQuickFix?: (fixId: string, label?: string) => void;
}

let liveDiagOptions: DiagnosticsModalOptions | null = null;
const diagListeners = new Set<() => void>();

export function setDiagnosticsModalOptions(options: DiagnosticsModalOptions | null): void {
  liveDiagOptions = options;
  for (const fn of diagListeners) fn();
}

export function getDiagnosticsModalOptions(): DiagnosticsModalOptions | null {
  return liveDiagOptions;
}

export function subscribeDiagnosticsModal(listener: () => void): () => void {
  diagListeners.add(listener);
  return () => {
    diagListeners.delete(listener);
  };
}

export function updateDiagnosticsModalSnapshot(checks: DiagnosticCheckCardModel[], running: boolean): void {
  if (!liveDiagOptions) return;
  liveDiagOptions = { ...liveDiagOptions, checks, running };
  for (const fn of diagListeners) fn();
}
