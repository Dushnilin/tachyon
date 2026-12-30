import type { JSX } from 'preact';

export interface IconProps {
  size?: number;
  className?: string;
  strokeWidth?: number;
}

function SvgIcon({
  size = 16,
  className,
  strokeWidth = 2,
  children,
}: IconProps & { children: JSX.Element | JSX.Element[] }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      stroke-width={strokeWidth}
      stroke-linecap="round"
      stroke-linejoin="round"
      class={className}
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

function mkPath(d: string) {
  return (props: IconProps) => (
    <SvgIcon {...props}>
      <path d={d} />
    </SvgIcon>
  );
}

function mkCircle(d: string) {
  return (props: IconProps) => (
    <SvgIcon {...props}>
      <circle cx="12" cy="12" r="10" />
      <path d={d} />
    </SvgIcon>
  );
}

export const IconActivity = mkPath('M22 12h-4l-3 9L9 3l-3 9H2');
export const IconArrowUpRight = mkPath('M7 7h10v10M7 17 17 7');

export function IconGamepad(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <path d="M6 11h4M8 9v4M15 12h.01M18 10h.01" />
      <rect x="2" y="6" width="20" height="12" rx="4" />
    </SvgIcon>
  );
}

export const IconBookOpen = mkPath(
  'M12 7v14M3 18a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h5a4 4 0 0 1 4 4 4 4 0 0 1 4-4h5a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-6a3 3 0 0 0-3 3 3 3 0 0 0-3-3z',
);

export function IconBot(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <path d="M12 8V4H8M2 14h2M20 14h2M15 13v2M9 13v2" />
      <rect width="16" height="12" x="4" y="8" rx="2" />
    </SvgIcon>
  );
}

export const IconCircleSlash = mkCircle('M9 15 15 9');

export const IconHeart = mkPath(
  'M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z',
);
export const IconSend = mkPath(
  'M14.536 21.686a.5.5 0 0 0 .937-.024l6.5-19a.496.496 0 0 0-.635-.635l-19 6.5a.5.5 0 0 0-.024.937l7.93 3.18a2 2 0 0 1 1.112 1.11zM21.854 2.147l-10.94 10.939',
);
export const IconCheck = mkPath('M20 6 9 17l-5-5');
export const IconChevronDown = mkPath('m6 9 6 6 6-6');
export const IconChevronUp = mkPath('m18 15-6-6-6 6');
export const IconChevronLeft = mkPath('m15 18-6-6 6-6');
export const IconChevronRight = mkPath('m9 18 6-6-6-6');
export const IconClock = mkCircle('M12 6v6l4 2');
export const IconClose = mkPath('M18 6 6 18M6 6l12 12');

export function IconCopy(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect width="14" height="14" x="8" y="8" rx="2" ry="2" />
      <path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2" />
    </SvgIcon>
  );
}

export function IconCpu(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect width="16" height="16" x="4" y="4" rx="2" />
      <rect width="6" height="6" x="9" y="9" rx="1" />
      <path d="M15 2v2M15 20v2M2 15h2M2 9h2M20 15h2M20 9h2M9 2v2M9 20v2" />
    </SvgIcon>
  );
}

export function IconDashboard(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect width="7" height="7" x="3" y="3" rx="1" />
      <rect width="7" height="7" x="14" y="3" rx="1" />
      <rect width="7" height="7" x="14" y="14" rx="1" />
      <rect width="7" height="7" x="3" y="14" rx="1" />
    </SvgIcon>
  );
}

export const IconDownload = mkPath('M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M7 10l5 5 5-5M12 15V3');
export const IconEdit = mkPath('M12 20h9M16.5 3.5a2.121 2.121 0 1 1 3 3L7 19l-4 1 1-4Z');
export const IconExternalLink = mkPath('M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6');

export function IconEye(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0" />
      <circle cx="12" cy="12" r="3" />
    </SvgIcon>
  );
}

export const IconFileText = mkPath('M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7ZM14 2v4a2 2 0 0 0 2 2h4M10 9H8M16 13H8M16 17H8');
export const IconFilter = mkPath('M22 3H2l8 9.46V19l4 2v-8.54Z');
export const IconGlobe = mkCircle('M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20M2 12h20');
export const IconInfo = mkCircle('M12 16v-4M12 8h.01');

export function IconLayout(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect width="18" height="18" x="3" y="3" rx="2" />
      <path d="M3 9h18M9 21V9" />
    </SvgIcon>
  );
}

export const IconLink = mkPath('M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71');
export const IconList = mkPath('M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01');

export function IconLock(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect width="18" height="11" x="3" y="11" rx="2" ry="2" />
      <path d="M7 11V7a5 5 0 0 1 10 0v4" />
    </SvgIcon>
  );
}

export const IconLogOut = mkPath('M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4M16 17l5-5-5-5M21 12H9');
export const IconMenu = mkPath('M4 6h16M4 12h16M4 18h16');

export function IconNetwork(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect x="16" y="16" width="6" height="6" rx="1" />
      <rect x="2" y="16" width="6" height="6" rx="1" />
      <rect x="9" y="2" width="6" height="6" rx="1" />
      <path d="M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3M12 12V8" />
    </SvgIcon>
  );
}

export const IconPlay = mkPath('M6 3l14 9-14 9Z');
export const IconPlus = mkPath('M5 12h14M12 5v14');

export function IconQrCode(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect width="5" height="5" x="3" y="3" rx="1" />
      <rect width="5" height="5" x="16" y="3" rx="1" />
      <rect width="5" height="5" x="3" y="16" rx="1" />
      <path d="M21 16h-3a2 2 0 0 0-2 2v3M21 21v.01M12 7v3a2 2 0 0 1-2 2H7M3 12h.01M12 3h.01M12 16v.01M16 12h1M21 12v.01M12 21v-1" />
    </SvgIcon>
  );
}

export const IconRefresh = mkPath('M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8M21 3v5h-5M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16M8 16H3v5');
export const IconRocket = mkPath('M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09zM12 15l-3-3a22 22 0 0 1 2-3.95A12.88 12.88 0 0 1 22 2c0 2.72-.78 7.5-6 11a22.35 22.35 0 0 1-4 2zM9 12H4s.55-3.03 2-4c1.62-1.08 5 0 5 0M12 15v5s3.03-.55 4-2c1.08-1.62 0-5 0-5');

export function IconRoute(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <circle cx="6" cy="19" r="3" />
      <path d="M9 19h8.5a3.5 3.5 0 0 0 0-7h-11a3.5 3.5 0 0 1 0-7H15" />
      <circle cx="18" cy="5" r="3" />
    </SvgIcon>
  );
}

export function IconSearch(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <circle cx="11" cy="11" r="8" />
      <path d="m21 21-4.3-4.3" />
    </SvgIcon>
  );
}

export function IconServer(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <rect width="20" height="8" x="2" y="2" rx="2" ry="2" />
      <rect width="20" height="8" x="2" y="14" rx="2" ry="2" />
      <path d="M6 6h.01M6 18h.01" />
    </SvgIcon>
  );
}

export function IconSettings(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z" />
      <circle cx="12" cy="12" r="3" />
    </SvgIcon>
  );
}

export const IconShield = mkPath('M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z');
export const IconShuffle = mkPath('M2 18h1.4c1.3 0 2.5-.6 3.3-1.7l6.1-8.6c.7-1.1 2-1.7 3.3-1.7H22M18 2l4 4-4 4M2 6h1.9c1.5 0 2.9.9 3.6 2.2M22 18h-5.9c-1.3 0-2.6-.7-3.3-1.8l-.5-.8M18 14l4 4-4 4');
export const IconSliders = mkPath('M21 4h-7M10 4H3M21 12h-9M8 12H3M21 20h-5M12 20H3M14 2v4M8 10v4M16 18v4');
export const IconSparkles = mkPath('M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0zM20 3v4M22 5h-4');

export function IconCircleStop(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <circle cx="12" cy="12" r="10" />
      <rect x="9" y="9" width="6" height="6" rx="1" />
    </SvgIcon>
  );
}

export const IconCirclePlay = mkCircle('M10 8l6 4-6 4Z');
export const IconPause = mkPath('M6 4h4v16H6zM14 4h4v16h-4z');
export const IconTrash = mkPath('M3 6h18M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2M10 11v6M14 11v6');
export const IconUpload = mkPath('M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4M17 8l-5-5-5 5M12 3v12');

export function IconUsers(props: IconProps) {
  return (
    <SvgIcon {...props}>
      <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M22 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75" />
      <circle cx="9" cy="7" r="4" />
    </SvgIcon>
  );
}

export const IconWarning = mkPath('M21.73 18l-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3ZM12 9v4M12 17h.01');
export const IconWifi = mkPath('M12 20h.01M2 8.82a15 15 0 0 1 20 0M5 12.859a10 10 0 0 1 14 0M8.5 16.429a5 5 0 0 1 7 0');
export const IconWrench = mkPath('M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z');
export const IconZap = mkPath('M13 2 3 14h9l-1 8 10-12h-9Z');

let logoSeq = 0;

export function TachyonLogo({ size = 28, className }: IconProps) {
  const uid = `ty-logo-${++logoSeq}`;
  return (
    <svg
      viewBox="0 0 200 200"
      width={size}
      height={size}
      fill="none"
      class={['tachyon-project-logo', className].filter(Boolean).join(' ')}
      aria-label="Tachyon"
    >
      <defs>
        <linearGradient id={`${uid}-main`} x1="20%" y1="5%" x2="80%" y2="95%">
          <stop offset="0%" stop-color="#e0f2fe" />
          <stop offset="28%" stop-color="#64d2ff" />
          <stop offset="65%" stop-color="#0a84ff" />
          <stop offset="100%" stop-color="#0066cc" />
        </linearGradient>
        <linearGradient id={`${uid}-dark`} x1="0%" y1="0%" x2="100%" y2="100%">
          <stop offset="0%" stop-color="#0066cc" />
          <stop offset="100%" stop-color="#003366" />
        </linearGradient>
        <radialGradient id={`${uid}-glow`} cx="50%" cy="50%" r="48%">
          <stop offset="0%" stop-color="#64d2ff" stop-opacity="0.32" />
          <stop offset="100%" stop-color="#0a84ff" stop-opacity="0" />
        </radialGradient>
      </defs>
      <circle cx="100" cy="100" r="86" fill={`url(#${uid}-glow)`} />
      <path
        d="M 120 12 L 42 108 L 96 108 L 74 190 L 162 86 L 106 86 Z"
        fill={`url(#${uid}-dark)`}
      />
      <path
        d="M 120 12 L 42 108 L 96 108 L 74 190 L 152 88 L 104 88 Z"
        fill={`url(#${uid}-main)`}
      />
      <path
        d="M 120 12 L 42 108 L 91 108 L 104 88 L 78 88 Z"
        fill="#e0f2fe"
        opacity="0.5"
      />
    </svg>
  );
}
