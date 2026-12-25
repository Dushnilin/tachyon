import type { JSX } from 'preact';
import styles from './Controls.module.css';

export function Input({
  class: className,
  ...rest
}: JSX.HTMLAttributes<HTMLInputElement> & {
  type?: string;
  value?: string;
  placeholder?: string;
  disabled?: boolean;
  autoComplete?: string;
  autoFocus?: boolean;
  required?: boolean;
  readOnly?: boolean;
}) {
  return (
    <input
      class={[styles.input, className || ''].filter(Boolean).join(' ')}
      {...rest}
    />
  );
}

export function Select({
  class: className,
  children,
  ...rest
}: JSX.HTMLAttributes<HTMLSelectElement> & {
  value?: string;
  disabled?: boolean;
}) {
  return (
    <select
      class={[styles.select, className || ''].filter(Boolean).join(' ')}
      {...rest}
    >
      {children}
    </select>
  );
}

export function Toggle({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label?: string;
  disabled?: boolean;
}) {
  return (
    <label class={styles.toggleWrap}>
      <input
        type="checkbox"
        class={styles.toggleInput}
        checked={checked}
        disabled={disabled}
        onChange={(ev) => onChange((ev.target as HTMLInputElement).checked)}
      />
      <span class={styles.toggleTrack}>
        <span class={styles.toggleThumb} />
      </span>
      {label && <span>{label}</span>}
    </label>
  );
}

export interface TabItem {
  id: string;
  label: string;
}

export function Tabs({
  items,
  activeId,
  onSelect,
}: {
  items: TabItem[];
  activeId: string;
  onSelect: (id: string) => void;
}) {
  return (
    <div class={styles.tabs} role="tablist">
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="tab"
          aria-selected={item.id === activeId}
          class={`${styles.tab} ${item.id === activeId ? styles.tabActive : ''}`}
          onClick={() => onSelect(item.id)}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}
