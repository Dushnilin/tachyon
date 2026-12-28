import type { ComponentChildren } from 'preact';

function glyphBox(color: string, size: number, children: ComponentChildren): ComponentChildren {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke={color}
      stroke-width="1.85"
      stroke-linecap="round"
      stroke-linejoin="round"
      style={{ flexShrink: 0, display: 'block' }}
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

export function renderServiceGlyph(hint: string, size = 16): ComponentChildren {
  const k = hint.toLowerCase().trim();
  if (!k) return null;
  if (k.includes('youtube') || k.includes('ютуб') || k === 'yt' || /\byt\b/.test(k)) {
    return glyphBox('#ff453a', size, <><rect x="2" y="5" width="20" height="14" rx="4" /><polygon points="10 9 15.5 12 10 15 10 9" fill="#ff453a" /></>);
  }
  if (k.includes('discord') || k.includes('дискорд')) {
    return glyphBox('#5e9eff', size, <><rect x="3" y="6" width="18" height="12" rx="4" /><circle cx="9" cy="12" r="1.3" fill="#5e9eff" /><circle cx="15" cy="12" r="1.3" fill="#5e9eff" /><path d="M8 6V4m8 2V4" /></>);
  }
  if (k.includes('telegram') || k.includes('телеграм') || k === 't.me' || k === 'tg' || /\btg\b/.test(k)) {
    return glyphBox('#38bdf8', size, <><path d="m22 2-7 20-4-9-9-4Z" /><path d="M22 2 11 13" /></>);
  }
  if (k.includes('chatgpt') || k.includes('openai') || k.includes('gpt') || k === 'ai' || /\bai\b/.test(k)) {
    return glyphBox('#30d158', size, <><path d="M12 2a4.5 4.5 0 0 1 4.2 3 4.5 4.5 0 0 1 3.8 6.8 4.5 4.5 0 0 1-2.2 6.2 4.5 4.5 0 0 1-7.6 1 4.5 4.5 0 0 1-5.8-4 4.5 4.5 0 0 1 1.6-6.5A4.5 4.5 0 0 1 12 2Z" /><circle cx="12" cy="12" r="2.5" /></>);
  }
  if (k.includes('claude') || k.includes('anthropic')) {
    return glyphBox('#ff9f0a', size, <><path d="M12 2v20M2 12h20M4.9 4.9l14.2 14.2M19.1 4.9 4.9 19.1" /><circle cx="12" cy="12" r="3" fill="var(--surface, #18181b)" /></>);
  }
  if (k.includes('gemini') || k.includes('google_ai')) {
    return glyphBox('#64d2ff', size, <path d="M12 2c.6 5.2 4.8 9.4 10 10-5.2.6-9.4 4.8-10 10-.6-5.2-4.8-9.4-10-10 5.2-.6 9.4-4.8 10-10Z" />);
  }
  if (k.includes('instagram') || k.includes('инста') || k.includes('meta') || k.includes('facebook')) {
    return glyphBox('#fb7185', size, <><rect x="3" y="3" width="18" height="18" rx="5" /><circle cx="12" cy="12" r="4" /><circle cx="17.5" cy="6.5" r="1" fill="#fb7185" /></>);
  }
  if (k.includes('x.com') || k.includes('twitter') || k.includes('твиттер')) {
    return glyphBox('currentColor', size, <path d="M4 4l16 16M20 4 4 20" />);
  }
  if (k.includes('tiktok') || k.includes('тикток')) {
    return glyphBox('#2dd4bf', size, <path d="M9 12a4 4 0 1 0 4 4V4a5 5 0 0 0 5 5" />);
  }
  if (k.includes('twitch') || k.includes('твич')) {
    return glyphBox('#38bdf8', size, <path d="M21 2H3v16h5v4l4-4h5l4-4V2zm-10 9V7m5 4V7" />);
  }
  if (k.includes('steam') || k.includes('steampowered') || k.includes('стим') || k === 'game') {
    return glyphBox('#60a5fa', size, <><rect x="2" y="6" width="20" height="12" rx="4" /><path d="M6 12h4M8 10v4" /><circle cx="15.5" cy="11" r="1" fill="#60a5fa" /><circle cx="17.5" cy="13" r="1" fill="#60a5fa" /></>);
  }
  if (k.includes('roblox') || k.includes('роблокс')) {
    return glyphBox('#3b82f6', size, <><rect x="4" y="4" width="16" height="16" rx="2.5" transform="rotate(12 12 12)" /><rect x="9.5" y="9.5" width="5" height="5" rx="0.8" transform="rotate(12 12 12)" /></>);
  }
  if (k.includes('spotify') || k.includes('спотифай')) {
    return glyphBox('#30d158', size, <><circle cx="12" cy="12" r="9.5" /><path d="M8 10c2.5-1 5.5-1 8 .5" /><path d="M8.5 13c2-.8 4.5-.8 6.5.4" /><path d="M9.5 15.8c1.5-.5 3-.5 4.5.3" /></>);
  }
  if (k.includes('netflix') || k.includes('нетфликс')) {
    return glyphBox('#ff453a', size, <path d="M7 3v18M17 3v18M7 3l10 18" />);
  }
  if (k.includes('github') || k.includes('гитхаб')) {
    return glyphBox('currentColor', size, <><circle cx="6" cy="6" r="2.5" /><circle cx="18" cy="6" r="2.5" /><circle cx="6" cy="18" r="2.5" /><path d="M6 8.5v7M18 8.5a6 6 0 0 1-6 6H6" /></>);
  }
  if (k.includes('rutracker') || k.includes('рутрекер')) {
    return glyphBox('#3b82f6', size, <><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" /><polyline points="7 10 12 15 17 10" /><line x1="12" y1="15" x2="12" y2="3" /></>);
  }
  if (k.includes('hdrezka') || k.includes('резка')) {
    return glyphBox('#ff9f0a', size, <><rect x="2" y="4" width="20" height="16" rx="3" /><path d="M2 8h20M7 4v4M12 4v4M17 4v4" /><polygon points="10 11 15 14 10 17 10 11" /></>);
  }
  if (k.includes('cloudflare') || k.includes('warp')) {
    return glyphBox('#ff9f0a', size, <path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z" />);
  }
  if (k.includes('fptn') || k === 'shield') {
    return glyphBox('#0a84ff', size, <><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z" /><path d="m9 12 2 2 4-4" /></>);
  }
  if (k.includes('whatsapp') || k.includes('ватсап')) {
    return glyphBox('#30d158', size, <path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z" />);
  }
  if (k.includes('google') || k.includes('гугл')) {
    return glyphBox('#3b82f6', size, <><circle cx="11" cy="11" r="7.5" /><path d="m20 20-3.8-3.8" /></>);
  }
  if (k === 'globe' || k === 'main' || k.includes('основн')) {
    return glyphBox('#0a84ff', size, <><circle cx="12" cy="12" r="10" /><line x1="2" y1="12" x2="22" y2="12" /><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" /></>);
  }
  return null;
}
