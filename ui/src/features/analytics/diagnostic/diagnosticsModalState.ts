export interface DiagnosticCheckCardModel {
  id: string;
  label: string;
  status: 'ok' | 'warn' | 'error' | 'skipped' | 'idle';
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
  completedCount?: number;
  activeCheckLabel?: string;
  preExpandId?: string;
  onRunChecks: () => Promise<void> | void;
  onOpenDoctor?: (runFixOnOpen?: boolean) => void;
  onOpenAiDoctor?: () => void;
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

export function updateDiagnosticsModalSnapshot(
  checks: DiagnosticCheckCardModel[],
  running: boolean,
  completedCount?: number,
  activeCheckLabel?: string,
): void {
  if (!liveDiagOptions) return;
  liveDiagOptions = {
    ...liveDiagOptions,
    checks,
    running,
    completedCount,
    activeCheckLabel,
  };
  for (const fn of diagListeners) fn();
}
