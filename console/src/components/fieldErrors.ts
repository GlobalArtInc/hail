import type { FieldError } from '../api/contract';
import type { ApiError } from '../api/errors';
import { t } from '../i18n';
import type { MessageKey, MessageParams } from '../i18n';

export type FieldMessages = Record<string, MessageKey>;

export function messagesFor(
  errors: readonly FieldError[],
  table: FieldMessages,
  params: MessageParams = {},
): Record<string, string> {
  const result: Record<string, string> = {};
  for (const error of errors) {
    const key = table[`${error.field}:${error.code}`] ?? table[error.field];
    if (key !== undefined && result[error.field] === undefined) {
      result[error.field] = t(key, params);
    }
  }
  return result;
}

export function serverFieldErrors(error: ApiError | null): FieldError[] {
  return error === null ? [] : error.fieldErrors;
}
