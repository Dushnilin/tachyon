import type { ComponentChildren } from 'preact';
import styles from './Badge.module.css';

export type BadgeTone = 'neutral' | 'ok' | 'warn' | 'err' | 'accent';

export function Badge({
  tone = 'neutral',
  children,
}: {
  tone?: BadgeTone;
  children: ComponentChildren;
}) {
  return <span class={`${styles.badge} ${styles[tone]}`}>{children}</span>;
}
