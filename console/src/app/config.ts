export type ApiMode = 'mock' | 'http';

export function resolveApiMode(value: string | undefined, dev: boolean): ApiMode {
  if (value === undefined || value === '') {
    return dev ? 'mock' : 'http';
  }
  if (value === 'mock' || value === 'http') {
    return value;
  }
  throw new Error(`VITE_HAIL_API must be "mock" or "http", got "${value}"`);
}

export const apiMode: ApiMode = resolveApiMode(import.meta.env.VITE_HAIL_API, import.meta.env.DEV);

export const devPanelEnabled: boolean = import.meta.env.DEV && apiMode === 'mock';

export const brandName = 'Hail';
export const authorizePath = '/oauth/authorize';

export const routerBasename: string = import.meta.env.BASE_URL.replace(/\/$/, '');
