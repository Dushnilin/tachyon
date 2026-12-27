/// <reference types="vite/client" />

declare const __TACHYON_EDITION__: 'full' | 'light';
declare const __TACHYON_BUILD_ID__: string;
declare const __TACHYON_RU_DICT_EMPTY__: boolean;
declare function E(
  tag: unknown,
  attrs?: unknown,
  children?: unknown,
): HTMLElement;
declare function _(key: string, ...args: unknown[]): string;
declare const L: Record<string, unknown>;
