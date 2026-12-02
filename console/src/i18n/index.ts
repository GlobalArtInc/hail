import en from './en.json';
import { formatMessage } from './format';
import type { MessageParams } from './format';

export type MessageKey = keyof typeof en;
export type { MessageParams };

export const messages: Record<MessageKey, string> = en;

export function t(key: MessageKey, params?: MessageParams): string {
  return Object.hasOwn(messages, key) ? formatMessage(messages[key], params) : key;
}
