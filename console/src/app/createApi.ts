import type { AdminApi } from '../api/adminApi';
import { HttpAdminApi } from '../api/http/HttpAdminApi';
import { apiMode } from './config';

export async function createApi(): Promise<AdminApi> {
  if ((import.meta.env.VITE_HAIL_API === 'mock' || import.meta.env.DEV) && apiMode === 'mock') {
    const { createMockApi } = await import('./createMockApi');
    return createMockApi();
  }
  return new HttpAdminApi();
}
