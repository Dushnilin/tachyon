import type { ComponentChildren } from 'preact';
import styles from './Card.module.css';

export interface CardProps {
  title?: string;
  subtitle?: string;
  actions?: ComponentChildren;
  children: ComponentChildren;
  className?: string;
}

export function Card({
  title,
  subtitle,
  actions,
  children,
  className,
}: CardProps) {
  return (
    <section class={[styles.card, className || ''].filter(Boolean).join(' ')}>
      {(title || actions) && (
        <header class={styles.header}>
          <div>
            {title && <h2 class={styles.title}>{title}</h2>}
            {subtitle && <p class={styles.subtitle}>{subtitle}</p>}
          </div>
          {actions && <div class={styles.actions}>{actions}</div>}
        </header>
      )}
      <div class={styles.body}>{children}</div>
    </section>
  );
}
