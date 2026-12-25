import type { ComponentChildren, JSX } from 'preact';
import styles from './Button.module.css';

export interface ButtonProps
  extends Omit<JSX.HTMLAttributes<HTMLButtonElement>, 'size'> {
  variant?: 'default' | 'primary' | 'danger' | 'ghost';
  size?: 'sm' | 'md';
  disabled?: boolean;
  type?: 'button' | 'submit' | 'reset';
  children: ComponentChildren;
}

export function Button({
  variant = 'default',
  size = 'md',
  type = 'button',
  class: className,
  children,
  ...rest
}: ButtonProps) {
  const cls = [
    styles.btn,
    styles[variant],
    size === 'sm' ? styles.sm : '',
    className || '',
  ]
    .filter(Boolean)
    .join(' ');
  return (
    <button type={type} class={cls} {...rest}>
      {children}
    </button>
  );
}
