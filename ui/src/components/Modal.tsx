import type { ComponentChildren } from 'preact';
import { useEffect, useRef } from 'preact/hooks';
import { tr } from '../i18n';
import { closeModal, useModals, type ModalSpec } from '../store/modalStore';
import { IconClose } from './Icons';

export interface ModalActionsProps {
  children: ComponentChildren;
  className?: string;
}

export function ModalActions({ children, className }: ModalActionsProps) {
  return (
    <div class={['ty-modal__actions', className].filter(Boolean).join(' ')}>
      {children}
    </div>
  );
}

function sizeClass(size?: ModalSpec['size']): string {
  if (size === 'sm') return 'ty-modal--compact';
  if (size === 'lg') return 'ty-modal--wide';
  if (size === 'xl') return 'ty-modal--xl';
  return 'ty-modal--default';
}

export function ModalHost() {
  const modals = useModals();
  const prevOverflowRef = useRef<string | null>(null);
  const overlayDownRef = useRef<string | null>(null);

  useEffect(() => {
    if (typeof document === 'undefined') return;
    if (modals.length > 0) {
      if (prevOverflowRef.current === null) {
        prevOverflowRef.current = document.body.style.overflow;
      }
      document.body.style.overflow = 'hidden';
    } else if (prevOverflowRef.current !== null) {
      document.body.style.overflow = prevOverflowRef.current;
      prevOverflowRef.current = null;
    }
  }, [modals.length]);

  useEffect(() => {
    return () => {
      if (typeof document !== 'undefined' && prevOverflowRef.current !== null) {
        document.body.style.overflow = prevOverflowRef.current;
        prevOverflowRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (modals.length === 0 || typeof window === 'undefined') return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      const top = modals[modals.length - 1];
      if (top && top.closable !== false) {
        event.preventDefault();
        closeModal(top.id);
      }
    };
    const win = window;
    win.addEventListener('keydown', onKeyDown);
    return () => win.removeEventListener('keydown', onKeyDown);
  }, [modals]);

  if (modals.length === 0) return null;

  return (
    <>
      {modals.map((modal, idx) => {
        const isTop = idx === modals.length - 1;
        const closable = modal.closable !== false;
        return (
          <div
            key={modal.id}
            class="ty-modal-overlay"
            style={{ zIndex: 1200 + idx * 10 }}
            role="presentation"
            onMouseDown={(event) => {
              overlayDownRef.current =
                closable && isTop && event.target === event.currentTarget ? modal.id : null;
            }}
            onClick={(event) => {
              const startedOnOverlay = overlayDownRef.current === modal.id;
              overlayDownRef.current = null;
              if (startedOnOverlay && closable && event.target === event.currentTarget && isTop) {
                closeModal(modal.id);
              }
            }}
          >
            <div
              class={`ty-modal ${sizeClass(modal.size)}`}
              role="dialog"
              aria-modal={isTop ? 'true' : undefined}
              aria-label={modal.title}
              data-modal-id={modal.id}
              onClick={(event) => event.stopPropagation()}
              onScroll={(event) => {
                const el = event.currentTarget as HTMLDivElement;
                if (el.scrollTop !== 0) el.scrollTop = 0;
                if (el.scrollLeft !== 0) el.scrollLeft = 0;
              }}
            >
              <div class="ty-modal__header">
                <h3 class="ty-modal__title">{modal.title}</h3>
                {closable && (
                  <button
                    type="button"
                    class="ty-modal__close"
                    aria-label={tr('Закрыть', 'Close')}
                    onClick={() => closeModal(modal.id)}
                  >
                    <IconClose size={16} />
                  </button>
                )}
              </div>
              <div class="ty-modal__body">{modal.content}</div>
            </div>
          </div>
        );
      })}
    </>
  );
}
