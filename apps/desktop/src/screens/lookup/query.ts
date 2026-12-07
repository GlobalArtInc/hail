export const QUERY_DEBOUNCE_MS = 250;
export const MAX_QUERY_CHARS = 64;
export const MIN_DIRECTORY_QUERY_CHARS = 2;

function isControl(char: string): boolean {
  const code = char.codePointAt(0) ?? 0;
  return code < 0x20 || (code >= 0x7f && code < 0xa0);
}

export function normaliseQuery(text: string): string {
  const plain = Array.from(text, (char) => (isControl(char) ? ' ' : char)).join('');
  return plain.trim().replace(/\s+/gu, ' ');
}

export function queryLength(text: string): number {
  return Array.from(text).length;
}

export function directoryQueryReady(text: string): boolean {
  return queryLength(text) >= MIN_DIRECTORY_QUERY_CHARS;
}

export function sourceHost(source: string | null): string | null {
  if (source === null) {
    return null;
  }
  try {
    return new URL(source).host || source;
  } catch {
    return source;
  }
}
