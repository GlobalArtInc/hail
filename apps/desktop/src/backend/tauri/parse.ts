export type Parse<T> = (value: unknown) => T;
export type Fields = Readonly<Record<string, unknown>>;

class WireError extends Error {}

export function fail(): never {
  throw new WireError('unexpected value in a stream message');
}

export function isFields(value: unknown): value is Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function fields(value: unknown): Fields {
  return isFields(value) ? value : fail();
}

export function isList(value: unknown): value is readonly unknown[] {
  return Array.isArray(value);
}

export function text(value: unknown): string {
  return typeof value === 'string' ? value : fail();
}

export function flag(value: unknown): boolean {
  return typeof value === 'boolean' ? value : fail();
}

export function count(value: unknown): number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : fail();
}

export function real(value: unknown): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fail();
}

export function nullable<T>(parse: Parse<T>): Parse<T | null> {
  return (value) => (value === null ? null : parse(value));
}

export function optional<T>(parse: Parse<T>): Parse<T | null> {
  return (value) => (value === undefined || value === null ? null : parse(value));
}

export function list<T>(parse: Parse<T>): Parse<readonly T[]> {
  return (value) => (isList(value) ? value.map((item) => parse(item)) : fail());
}

export function oneOf<T extends string>(options: readonly T[]): Parse<T> {
  return (value) => options.find((option) => option === value) ?? fail();
}

export function guarded<T>(parse: Parse<T>, value: unknown): T | null {
  try {
    return parse(value);
  } catch (error) {
    if (error instanceof WireError) {
      return null;
    }
    throw error;
  }
}
