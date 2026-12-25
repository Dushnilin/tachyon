export type IconName =
  | 'dashboard'
  | 'sections'
  | 'outbounds'
  | 'balancers'
  | 'conditions'
  | 'monitoring'
  | 'devices'
  | 'dns'
  | 'settings'
  | 'wizard'
  | 'updates'
  | 'servers'
  | 'parental'
  | 'diagnostic'
  | 'studio'
  | 'search'
  | 'shield'
  | 'menu'
  | 'sun'
  | 'logout';

const PATHS: Record<IconName, string> = {
  dashboard: 'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  sections: 'M4 6h16M4 12h10M4 18h14',
  outbounds: 'M5 12h14M13 6l6 6-6 6',
  balancers: 'M12 3v18M4 9l4-4 4 4M12 15l4 4 4-4',
  conditions: 'M6 4v16M18 4v16M6 12h12',
  monitoring: 'M3 12h4l3-7 4 14 3-7h4',
  devices: 'M4 6h16v10H4zM9 20h6',
  dns: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18',
  settings: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v3M12 19v3M2 12h3M19 12h3',
  wizard: 'M4 20l10-10M15 4l1 3 3 1-3 1-1 3-1-3-3-1 3-1z',
  updates: 'M12 4v10M8 10l4 4 4-4M4 19h16',
  servers: 'M4 5h16v5H4zM4 14h16v5H4z',
  parental: 'M12 3l7 4v5c0 5-3.5 8-7 9-3.5-1-7-4-7-9V7z',
  diagnostic: 'M4 13h4l2-5 4 10 2-5h4',
  studio: 'M4 4h16v16H4zM8 16l3-4 3 3 2-3',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4',
  shield: 'M12 3l7 3v6c0 4.5-3 7.5-7 9-4-1.5-7-4.5-7-9V6z',
  menu: 'M4 7h16M4 12h16M4 17h16',
  sun: 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v2M12 20v2M2 12h2M20 12h2',
  logout: 'M9 4H5v16h4M16 8l4 4-4 4M9 12h11',
};

export function Icon({ name, size = 16 }: { name: IconName; size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width="1.8"
      stroke-linecap="round"
      stroke-linejoin="round"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}

export function TachyonMark({ size = 22 }: { size?: number }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
    >
      <rect
        x="2"
        y="2"
        width="20"
        height="20"
        rx="6"
        fill="var(--ty-elevated)"
        stroke="var(--ty-border-strong)"
      />
      <path
        d="M7 8h10M12 8v9"
        stroke="var(--ty-accent)"
        stroke-width="2.2"
        stroke-linecap="round"
      />
    </svg>
  );
}
