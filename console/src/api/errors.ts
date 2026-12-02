import type { FieldError, Problem } from './contract';

export class ApiError extends Error {
  readonly problem: Problem;

  constructor(problem: Problem) {
    super(`${problem.code} (${String(problem.status)})`);
    this.name = 'ApiError';
    this.problem = problem;
  }

  get code(): string {
    return this.problem.code;
  }

  get status(): number {
    return this.problem.status;
  }

  get requestId(): string | null {
    return this.problem.request_id ?? null;
  }

  get fieldErrors(): FieldError[] {
    return this.problem.errors ?? [];
  }
}

export function isApiError(value: unknown): value is ApiError {
  return value instanceof ApiError;
}

export function problem(status: number, code: string, extra: Partial<Problem> = {}): ApiError {
  return new ApiError({ type: 'about:blank', status, code, ...extra });
}

export function parseProblem(value: unknown, fallbackStatus: number): Problem {
  if (typeof value === 'object' && value !== null) {
    const record = value as Record<string, unknown>;
    if (typeof record.code === 'string' && typeof record.status === 'number') {
      const result: Problem = {
        type: typeof record.type === 'string' ? record.type : 'about:blank',
        status: record.status,
        code: record.code,
      };
      if (typeof record.title === 'string') {
        result.title = record.title;
      }
      if (typeof record.detail === 'string') {
        result.detail = record.detail;
      }
      if (typeof record.request_id === 'string') {
        result.request_id = record.request_id;
      }
      if (typeof record.sign_in_url === 'string') {
        result.sign_in_url = record.sign_in_url;
      }
      if (typeof record.retry_after_seconds === 'number') {
        result.retry_after_seconds = record.retry_after_seconds;
      }
      if (Array.isArray(record.errors)) {
        result.errors = record.errors.filter(isFieldError);
      }
      return result;
    }
  }
  return { type: 'about:blank', status: fallbackStatus, code: 'unparseable_error' };
}

function isFieldError(value: unknown): value is FieldError {
  if (typeof value !== 'object' || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return typeof record.field === 'string' && typeof record.code === 'string';
}
