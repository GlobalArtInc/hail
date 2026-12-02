import type { ReactNode } from 'react';

export type IconName =
  | 'phone'
  | 'phone-filled'
  | 'phone-off'
  | 'phone-crossed'
  | 'phone-dot'
  | 'keypad'
  | 'star'
  | 'star-filled'
  | 'clock'
  | 'book-user'
  | 'voicemail'
  | 'settings'
  | 'bell-off'
  | 'triangle-alert'
  | 'circle-alert'
  | 'lock'
  | 'lock-open'
  | 'mic-off'
  | 'pause'
  | 'transfer'
  | 'plus'
  | 'minus'
  | 'headphones'
  | 'volume'
  | 'search'
  | 'wifi'
  | 'wifi-off'
  | 'copy'
  | 'download'
  | 'activity'
  | 'check'
  | 'more'
  | 'chevron-updown'
  | 'chevron-right'
  | 'backspace'
  | 'info'
  | 'contact'
  | 'arrow-down-left'
  | 'arrow-up-right'
  | 'arrow-left'
  | 'user'
  | 'globe'
  | 'play'
  | 'shield'
  | 'key'
  | 'external'
  | 'laptop'
  | 'server'
  | 'x';

export type IconSize = 'sm' | 'md' | 'lg';

interface IconProps {
  readonly name: IconName;
  readonly size?: IconSize;
}

const HANDSET =
  'M6 3.5h3l1.6 4.4-2.1 1.4a11 11 0 0 0 6.2 6.2l1.4-2.1 4.4 1.6v3a2 2 0 0 1-2.2 2A17 17 0 0 1 4 5.7a2 2 0 0 1 2-2.2z';

const SHAPES: Readonly<Record<IconName, ReactNode>> = {
  phone: <path d={HANDSET} />,
  'phone-filled': <path d={HANDSET} fill="currentColor" stroke="none" />,
  'phone-off': (
    <g transform="rotate(135 12 12)">
      <path d={HANDSET} />
    </g>
  ),
  'phone-crossed': (
    <>
      <path d={HANDSET} />
      <path d="M3 3l18 18" />
    </>
  ),
  'phone-dot': (
    <>
      <path d={HANDSET} />
      <circle cx="19" cy="5" r="3.5" fill="currentColor" stroke="none" />
    </>
  ),
  keypad: (
    <>
      <circle cx="6" cy="5" r="1.3" />
      <circle cx="12" cy="5" r="1.3" />
      <circle cx="18" cy="5" r="1.3" />
      <circle cx="6" cy="11" r="1.3" />
      <circle cx="12" cy="11" r="1.3" />
      <circle cx="18" cy="11" r="1.3" />
      <circle cx="6" cy="17" r="1.3" />
      <circle cx="12" cy="17" r="1.3" />
      <circle cx="18" cy="17" r="1.3" />
    </>
  ),
  star: <path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.8l-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z" />,
  'star-filled': (
    <path
      fill="currentColor"
      d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.8l-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z"
    />
  ),
  clock: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 7.5V12l3 2" />
    </>
  ),
  'book-user': (
    <>
      <path d="M5 4.5A1.5 1.5 0 0 1 6.5 3H19v15H6.5A1.5 1.5 0 0 0 5 19.5z" />
      <path d="M5 19.5A1.5 1.5 0 0 0 6.5 21H19" />
      <circle cx="12" cy="9" r="2.2" />
      <path d="M8.5 14.5a3.5 3.5 0 0 1 7 0" />
    </>
  ),
  voicemail: (
    <>
      <circle cx="6.5" cy="12" r="3.5" />
      <circle cx="17.5" cy="12" r="3.5" />
      <path d="M6.5 15.5h11" />
    </>
  ),
  settings: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1" />
    </>
  ),
  'bell-off': (
    <path d="M3 3l18 18M9 4.6A6 6 0 0 1 18 10v3.5l1.5 3H8M6.2 7.6A6 6 0 0 0 6 10v3.5l-1.5 3H16M10 19.5a2 2 0 0 0 4 0" />
  ),
  'triangle-alert': (
    <>
      <path d="M12 4l9 16H3z" />
      <path d="M12 10v4M12 17h.01" />
    </>
  ),
  'circle-alert': (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 8v4.5M12 16h.01" />
    </>
  ),
  lock: (
    <>
      <rect x="5" y="10.5" width="14" height="10" rx="2" />
      <path d="M8 10.5V7.5a4 4 0 0 1 8 0v3" />
    </>
  ),
  'lock-open': (
    <>
      <rect x="5" y="10.5" width="14" height="10" rx="2" />
      <path d="M8 10.5V7.5a4 4 0 0 1 7.7-1.5" />
    </>
  ),
  'mic-off': (
    <>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M4 4l16 16" />
    </>
  ),
  pause: <path d="M9 5v14M15 5v14" />,
  transfer: <path d="M4 8h15M15 4l4 4-4 4M20 16H5M9 12l-4 4 4 4" />,
  plus: <path d="M12 5v14M5 12h14" />,
  minus: <path d="M5 12h14" />,
  headphones: (
    <>
      <path d="M4 15v-3a8 8 0 0 1 16 0v3" />
      <rect x="3.5" y="14" width="4" height="6" rx="1.5" />
      <rect x="16.5" y="14" width="4" height="6" rx="1.5" />
    </>
  ),
  volume: (
    <>
      <path d="M4 9.5h3.5L12 6v12l-4.5-3.5H4z" />
      <path d="M15.5 9.5a3.5 3.5 0 0 1 0 5M18 7a7 7 0 0 1 0 10" />
    </>
  ),
  search: (
    <>
      <circle cx="11" cy="11" r="6.5" />
      <path d="M16 16l4.5 4.5" />
    </>
  ),
  wifi: <path d="M8.5 16.5a5 5 0 0 1 7 0M5 13a10 10 0 0 1 14 0M2 9.5a15 15 0 0 1 20 0M12 20h.01" />,
  'wifi-off': (
    <path d="M3 3l18 18M8.5 16.5a5 5 0 0 1 7 0M5 13a10 10 0 0 1 5-2.7M14.5 10.4A10 10 0 0 1 19 13M2 9.5a15 15 0 0 1 4.5-2.8M11 5.6a15 15 0 0 1 11 3.9M12 20h.01" />
  ),
  copy: (
    <>
      <rect x="8.5" y="8.5" width="11" height="11" rx="2" />
      <path d="M15.5 8.5V6a1.5 1.5 0 0 0-1.5-1.5H6A1.5 1.5 0 0 0 4.5 6v8A1.5 1.5 0 0 0 6 15.5h2.5" />
    </>
  ),
  download: <path d="M12 4v11M7.5 10.5L12 15l4.5-4.5M4.5 19.5h15" />,
  activity: <path d="M3 12h4l2.5-6 5 12 2.5-6h4" />,
  check: <path d="M5 12.5l4.5 4.5L19 7.5" />,
  more: (
    <>
      <circle cx="5.5" cy="12" r="1.2" fill="currentColor" />
      <circle cx="12" cy="12" r="1.2" fill="currentColor" />
      <circle cx="18.5" cy="12" r="1.2" fill="currentColor" />
    </>
  ),
  'chevron-updown': <path d="M8 9l4-4 4 4M8 15l4 4 4-4" />,
  'chevron-right': <path d="M9.5 6l6 6-6 6" />,
  backspace: (
    <>
      <path d="M8.5 5H20v14H8.5L3 12z" />
      <path d="M11.5 9.5l5 5M16.5 9.5l-5 5" />
    </>
  ),
  info: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5M12 8h.01" />
    </>
  ),
  contact: (
    <>
      <rect x="3" y="5" width="18" height="14" rx="2" />
      <path d="M7 10h4M7 14h10" />
    </>
  ),
  'arrow-down-left': <path d="M18 6L6 18M6 9.5V18h8.5" />,
  'arrow-up-right': <path d="M6 18L18 6M9.5 6H18v8.5" />,
  'arrow-left': <path d="M19 12H5M10.5 6.5L5 12l5.5 5.5" />,
  user: (
    <>
      <circle cx="12" cy="8" r="4" />
      <path d="M4.5 20a7.5 7.5 0 0 1 15 0" />
    </>
  ),
  globe: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M3.5 12h17M12 3.5c2.5 2.6 3.5 5.4 3.5 8.5s-1 5.9-3.5 8.5c-2.5-2.6-3.5-5.4-3.5-8.5s1-5.9 3.5-8.5z" />
    </>
  ),
  play: <path d="M8 5l11 7-11 7z" />,
  shield: <path d="M12 3l7.5 3v5.5c0 4.5-3.2 8-7.5 9.5-4.3-1.5-7.5-5-7.5-9.5V6z" />,
  key: (
    <>
      <circle cx="8" cy="15" r="4" />
      <path d="M11 12l8-8M16 7l2 2M14 9l2 2" />
    </>
  ),
  external: (
    <path d="M14 4h6v6M20 4l-9 9M18 14v4.5A1.5 1.5 0 0 1 16.5 20h-11A1.5 1.5 0 0 1 4 18.5v-11A1.5 1.5 0 0 1 5.5 6H10" />
  ),
  laptop: (
    <>
      <rect x="4.5" y="5" width="15" height="10" rx="1.5" />
      <path d="M2.5 19h19" />
    </>
  ),
  server: (
    <>
      <rect x="4" y="4" width="16" height="6" rx="1.5" />
      <rect x="4" y="14" width="16" height="6" rx="1.5" />
      <path d="M8 7h.01M8 17h.01" />
    </>
  ),
  x: <path d="M18 6L6 18M6 6l12 12" />,
};

const SIZE_CLASS: Readonly<Record<IconSize, string>> = {
  sm: 'icon icon-sm',
  md: 'icon',
  lg: 'icon icon-lg',
};

export function Icon({ name, size = 'md' }: IconProps) {
  return (
    <svg className={SIZE_CLASS[size]} viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      {SHAPES[name]}
    </svg>
  );
}

export function Logo() {
  return (
    <svg
      className="logo"
      viewBox="0 0 32 32"
      width="40"
      height="40"
      aria-hidden="true"
      focusable="false"
    >
      <rect width="32" height="32" rx="9" fill="var(--color-accent-solid)" />
      <path
        d="M10 8v16M10 17.5c0-3 2-5 4.5-5S19 14.5 19 17.5V24"
        stroke="#fff"
        strokeWidth="2.6"
        fill="none"
        strokeLinecap="round"
      />
      <path
        d="M21.5 7.5a5 5 0 0 1 3 3"
        stroke="#fff"
        strokeWidth="2.2"
        fill="none"
        strokeLinecap="round"
      />
    </svg>
  );
}
