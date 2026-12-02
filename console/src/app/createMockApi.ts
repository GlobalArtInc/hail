import { MockAdminApi } from '../api/mock/MockAdminApi';
import { mockControls } from './mockControls';

export function createMockApi(): MockAdminApi {
  mockControls.applyUrl(window.location.search, window.location.pathname);
  return new MockAdminApi({
    latencyMs: 250,
    scenario: () => mockControls.getSnapshot().scenario,
    devMode: () => mockControls.getSnapshot().devMode,
    storage: window.sessionStorage,
  });
}
