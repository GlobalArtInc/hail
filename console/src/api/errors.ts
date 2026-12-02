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

function member(value: object, name: string): unknown {
  return name in value ? Reflect.get(value, name) : undefined;
}

export function parseProblem(value: unknown, fallbackStatus: number): Problem {
  if (typeof value === 'object' && value !== null) {
    const code = member(value, 'code');
    const status = member(value, 'status');
    if (typeof code === 'string' && typeof status === 'number') {
      const type = member(value, 'type');
      const result: Problem = {
        type: typeof type === 'string' ? type : 'about:blank',
        status,
        code,
      };
      const title = member(value, 'title');
      if (typeof title === 'string') {
        result.title = title;
      }
      const detail = member(value, 'detail');
      if (typeof detail === 'string') {
        result.detail = detail;
      }
      const requestId = member(value, 'request_id');
      if (typeof requestId === 'string') {
        result.request_id = requestId;
      }
      const signInUrl = member(value, 'sign_in_url');
      if (typeof signInUrl === 'string') {
        result.sign_in_url = signInUrl;
      }
      const retryAfter = member(value, 'retry_after_seconds');
      if (typeof retryAfter === 'number') {
        result.retry_after_seconds = retryAfter;
      }
      const errors = member(value, 'errors');
      if (Array.isArray(errors)) {
        result.errors = errors.filter(isFieldError);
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
  return typeof member(value, 'field') === 'string' && typeof member(value, 'code') === 'string';
}
