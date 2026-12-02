import type { AuditEntry, Page, SipServerFields } from '../api/contract';
import { isApiError } from '../api/errors';
import type { ApiError } from '../api/errors';
import { MockAdminApi } from '../api/mock/MockAdminApi';
import type { Scenario } from '../api/mock/MockAdminApi';

export interface MockHarness {
  api: MockAdminApi;
  state: MockHarnessState;
}

export interface MockHarnessState {
  scenario: Scenario;
  devMode: boolean;
}

export function createMock(scenario: Scenario = 'default', devMode = false): MockHarness {
  const state: MockHarnessState = { scenario, devMode };
  const api = new MockAdminApi({
    latencyMs: 0,
    scenario: () => state.scenario,
    devMode: () => state.devMode,
  });
  return { api, state };
}

export async function rejection(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise;
  } catch (error) {
    if (isApiError(error)) {
      return error;
    }
    throw error;
  }
  throw new Error('expected a rejection');
}

export async function allAudit(api: MockAdminApi): Promise<AuditEntry[]> {
  const items: AuditEntry[] = [];
  let cursor: string | undefined;
  do {
    const page: Page<AuditEntry> = await api.listAudit({
      period: '30d',
      limit: 100,
      ...(cursor === undefined ? {} : { cursor }),
    });
    items.push(...page.items);
    cursor = page.next_cursor ?? undefined;
  } while (cursor !== undefined);
  return items;
}

export const TEST_SERVER: SipServerFields = {
  label: 'Test PBX',
  domain: 'test.example.com',
  port: null,
  registrar: null,
  outbound_proxy: null,
  register: true,
  register_expires: 3600,
  transport: 'tls',
  srtp: 'required',
  allow_self_signed: false,
  ca_pins: [],
  rport: true,
  keepalive: null,
  nat: { mode: 'none', urls: [] },
  dtmf: 'rfc2833',
  voicemail_number: null,
  credential_mode: 'static',
};
