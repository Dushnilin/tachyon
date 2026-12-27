import type { ComponentChildren } from 'preact';
import { useEffect, useState } from 'preact/hooks';

export interface ModalSpec {
  id?: string;
  title: string;
  content?: ComponentChildren;
  size?: 'sm' | 'md' | 'lg' | 'xl';
  closable?: boolean;
  onClose?: () => void;
}

export interface ModalEntry extends ModalSpec {
  id: string;
}

type Listener = () => void;

let nextId = 1;
let modals: ModalEntry[] = [];
const listeners = new Set<Listener>();

function emit(): void {
  for (const listener of listeners) {
    listener();
  }
}

export function openModal(spec: ModalSpec): string {
  const id = spec.id ?? `modal-${nextId++}`;
  const entry: ModalEntry = {
    closable: true,
    size: 'md',
    ...spec,
    id,
  };
  const existingIdx = modals.findIndex((m) => m.id === id);
  if (existingIdx >= 0) {
    modals = modals.map((m, idx) => (idx === existingIdx ? entry : m));
  } else {
    modals = [...modals, entry];
  }
  emit();
  return id;
}

export function closeModal(id?: string): void {
  if (modals.length === 0) return;
  const target = id
    ? modals.find((m) => m.id === id)
    : modals[modals.length - 1];
  if (!target) return;
  modals = modals.filter((m) => m.id !== target.id);
  emit();
  target.onClose?.();
}

export function closeAllModals(): void {
  if (modals.length === 0) return;
  const closing = [...modals];
  modals = [];
  emit();
  for (const item of closing) {
    item.onClose?.();
  }
}

export function getModals(): readonly ModalEntry[] {
  return modals;
}

export function subscribeModals(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useModals(): readonly ModalEntry[] {
  const [list, setList] = useState<readonly ModalEntry[]>(modals);
  useEffect(() => {
    setList(modals);
    return subscribeModals(() => setList(modals));
  }, []);
  return list;
}

export const modalStore = {
  openModal,
  closeModal,
  closeAllModals,
  getModals,
  subscribe: subscribeModals,
};
