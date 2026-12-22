import { useEffect, useId, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import { Icon } from './Icon';
import type { IconName } from './Icon';
import type { QualityLevel } from '../backend/types';

export type AvatarSize = 'md' | 'lg' | 'xl';
export type SheetRole = 'dialog' | 'alertdialog';

interface AvatarProps {
  readonly name: string | null;
  readonly size?: AvatarSize | undefined;
  readonly src?: string | null | undefined;
}

interface AvatarImageProps {
  readonly src: string;
  readonly size: AvatarSize;
}

interface SidebarItemProps {
  readonly href: string;
  readonly icon: IconName;
  readonly label: string;
  readonly current: boolean;
  readonly trailing?: ReactNode;
}

export interface TabItem {
  readonly href: string;
  readonly icon: IconName;
  readonly label: string;
  readonly current: boolean;
}

interface TabsProps {
  readonly label: string;
  readonly items: readonly TabItem[];
}

interface ListRowProps {
  readonly id?: string | undefined;
  readonly selected?: boolean | undefined;
  readonly avatar: string | null;
  readonly avatarSrc?: string | null | undefined;
  readonly title: ReactNode;
  readonly subtitle: ReactNode;
  readonly hint?: string | undefined;
  readonly tail?: ReactNode;
  readonly action?: ReactNode;
  readonly onSelect?: (() => void) | undefined;
}

interface TooltipProps {
  readonly text: string;
  readonly label?: string | undefined;
  readonly disabled?: boolean | undefined;
  readonly children: (describedBy: string) => ReactNode;
}

interface LevelMeterProps {
  readonly label: string;
  readonly percent: number;
  readonly segments?: number | undefined;
}

interface KeypadKeyProps {
  readonly digit: string;
  readonly letters: string;
  readonly disabled?: boolean | undefined;
  readonly onPress: (digit: string) => void;
}

interface QualityBarsProps {
  readonly level: QualityLevel;
}

interface SheetProps {
  readonly role?: SheetRole | undefined;
  readonly title: string;
  readonly description?: string | undefined;
  readonly onClose?: (() => void) | undefined;
  readonly footer: ReactNode;
  readonly children?: ReactNode;
  readonly onSubmit?: (() => void) | undefined;
}

interface HighlightProps {
  readonly text: string;
  readonly query: string;
}

const AVATAR_CLASS: Readonly<Record<AvatarSize, string>> = {
  md: 'avatar',
  lg: 'avatar avatar-lg',
  xl: 'avatar avatar-xl',
};

const DECORATIVE_ALT = '';

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

function inertBackground(scrim: HTMLElement): () => void {
  const marked: Element[] = [];
  let node: HTMLElement = scrim;
  while (node.parentElement !== null && node.parentElement !== document.body) {
    const parent: HTMLElement = node.parentElement;
    for (const sibling of Array.from(parent.children)) {
      if (sibling !== node && !sibling.hasAttribute('inert')) {
        sibling.setAttribute('inert', '');
        marked.push(sibling);
      }
    }
    node = parent;
  }
  for (const sibling of Array.from(document.body.children)) {
    if (sibling !== node && !sibling.hasAttribute('inert')) {
      sibling.setAttribute('inert', '');
      marked.push(sibling);
    }
  }
  return () => {
    for (const element of marked) {
      element.removeAttribute('inert');
    }
  };
}

export function initialsOf(name: string | null): string {
  if (name === null || name.trim() === '') {
    return '#';
  }
  const letters = name
    .trim()
    .split(/\s+/)
    .filter((word) => /^\p{L}/u.test(word))
    .slice(0, 2)
    .map((word) => word.charAt(0).toLocaleUpperCase());
  return letters.length === 0 ? '#' : letters.join('');
}

function AvatarImage({ src, size }: AvatarImageProps) {
  const [failed, setFailed] = useState(false);
  const [loaded, setLoaded] = useState(false);
  if (failed) {
    return null;
  }
  return (
    <img
      className={loaded ? 'avatar-img avatar-img-loaded' : 'avatar-img'}
      src={src}
      alt={DECORATIVE_ALT}
      draggable={false}
      loading={size === 'md' ? 'lazy' : 'eager'}
      decoding="async"
      onLoad={() => {
        setLoaded(true);
      }}
      onError={() => {
        setFailed(true);
      }}
    />
  );
}

export function Avatar({ name, size = 'md', src = null }: AvatarProps) {
  return (
    <span className={AVATAR_CLASS[size]} aria-hidden="true">
      {initialsOf(name)}
      {src === null ? null : <AvatarImage key={src} src={src} size={size} />}
    </span>
  );
}

export function SidebarItem({ href, icon, label, current, trailing }: SidebarItemProps) {
  return (
    <a href={href} aria-current={current ? 'page' : undefined}>
      <Icon name={icon} />
      <span>{label}</span>
      {trailing}
    </a>
  );
}

export function Tabs({ label, items }: TabsProps) {
  return (
    <nav className="prefs-tabs" aria-label={label}>
      {items.map((item) => (
        <a key={item.href} href={item.href} aria-current={item.current ? 'page' : undefined}>
          <Icon name={item.icon} />
          <span>{item.label}</span>
        </a>
      ))}
    </nav>
  );
}

export function ListRow({
  id,
  selected,
  avatar,
  avatarSrc,
  title,
  subtitle,
  hint,
  tail,
  action,
  onSelect,
}: ListRowProps) {
  const handleKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target === event.currentTarget && (event.key === 'Enter' || event.key === ' ')) {
      event.preventDefault();
      onSelect?.();
    }
  };
  return (
    <div className={`person${selected === true ? ' person-selected' : ''}`}>
      <div
        id={id}
        className="person-main"
        role="option"
        aria-selected={selected === true}
        tabIndex={-1}
        onClick={onSelect}
        onKeyDown={handleKey}
      >
        <Avatar name={avatar} src={avatarSrc ?? null} />
        <div title={hint}>
          <strong>{title}</strong>
          <span>{subtitle}</span>
        </div>
        {tail === undefined ? null : <span className="tail">{tail}</span>}
      </div>
      {action}
    </div>
  );
}

export function Tooltip({ text, label, disabled = false, children }: TooltipProps) {
  const id = useId();
  const bubble = (
    <span role="tooltip" id={id} className="tooltip">
      {text}
    </span>
  );
  if (disabled) {
    return (
      <span
        className="tooltip-host"
        tabIndex={0}
        role="button"
        aria-disabled="true"
        aria-label={label}
        aria-describedby={id}
      >
        <span aria-hidden="true">{children(id)}</span>
        {bubble}
      </span>
    );
  }
  return (
    <span className="tooltip-host">
      {children(id)}
      {bubble}
    </span>
  );
}

export function LevelMeter({ label, percent, segments = 16 }: LevelMeterProps) {
  const clamped = Math.min(100, Math.max(0, Math.round(percent)));
  const lit = Math.round((clamped / 100) * segments);
  const hotFrom = Math.floor(segments * 0.8);
  return (
    <span
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={clamped}
    >
      <span className="meter" aria-hidden="true">
        {Array.from({ length: segments }, (_, index) => (
          <i key={index} className={index < lit ? (index >= hotFrom ? 'on hot' : 'on') : ''} />
        ))}
      </span>
    </span>
  );
}

export function KeypadKey({ digit, letters, disabled, onPress }: KeypadKeyProps) {
  return (
    <button
      type="button"
      className="key"
      disabled={disabled}
      onClick={() => {
        onPress(digit);
      }}
    >
      <b>{digit}</b> <small>{letters}</small>
    </button>
  );
}

export function QualityBars({ level }: QualityBarsProps) {
  return (
    <span className={`bars ${level}`} aria-hidden="true">
      <i />
      <i />
      <i />
      <i />
    </span>
  );
}

export function Highlight({ text, query }: HighlightProps) {
  const needle = query.trim().toLocaleLowerCase();
  const start = needle === '' ? -1 : text.toLocaleLowerCase().indexOf(needle);
  if (start === -1) {
    return <>{text}</>;
  }
  const end = start + needle.length;
  return (
    <>
      {text.slice(0, start)}
      <mark>{text.slice(start, end)}</mark>
      {text.slice(end)}
    </>
  );
}

export function Sheet({
  role = 'dialog',
  title,
  description,
  onClose,
  footer,
  children,
  onSubmit,
}: SheetProps) {
  const titleId = useId();
  const descriptionId = useId();
  const containerRef = useRef<HTMLFormElement>(null);
  const scrimRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const scrim = scrimRef.current;
    return scrim === null ? undefined : inertBackground(scrim);
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (container === null) {
      return undefined;
    }
    const previous = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const preferred = container.querySelector<HTMLElement>('[data-autofocus]');
    const first = container.querySelector<HTMLElement>(FOCUSABLE);
    (preferred ?? first)?.focus();
    return () => {
      previous?.focus();
    };
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (container === null) {
      return undefined;
    }
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === 'Escape' && onClose !== undefined) {
        event.stopPropagation();
        onClose();
        return;
      }
      if (event.key !== 'Tab') {
        return;
      }
      const items = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE));
      const head = items[0];
      const tail = items[items.length - 1];
      if (head === undefined || tail === undefined) {
        return;
      }
      if (event.shiftKey && document.activeElement === head) {
        event.preventDefault();
        tail.focus();
      } else if (!event.shiftKey && document.activeElement === tail) {
        event.preventDefault();
        head.focus();
      }
    };
    container.addEventListener('keydown', onKeyDown);
    return () => {
      container.removeEventListener('keydown', onKeyDown);
    };
  }, [onClose]);

  return (
    <div className="sheet-scrim" ref={scrimRef}>
      <form
        ref={containerRef}
        className="sheet"
        role={role}
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={description === undefined ? undefined : descriptionId}
        onSubmit={(event) => {
          event.preventDefault();
          onSubmit?.();
        }}
      >
        <div className="sheet-head">
          <h2 id={titleId}>{title}</h2>
          {description === undefined ? null : <p id={descriptionId}>{description}</p>}
        </div>
        {children === undefined ? null : <div className="sheet-body">{children}</div>}
        <div className="sheet-foot">{footer}</div>
      </form>
    </div>
  );
}
