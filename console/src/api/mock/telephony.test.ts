import { describe, expect, it } from 'vitest';
import type { CreateSipAccountRequest } from '../contract';
import { TEST_SERVER, allAudit, createMock, rejection } from '../../test/mockApi';

describe('mock SIP servers', () => {
  it('seeds every server with valid fields', async () => {
    const { api } = createMock();
    for (const server of (await api.listSipServers({ limit: 100 })).items) {
      const full = await api.getSipServer(server.id);
      await api.updateSipServer(full.id, full, full.etag);
    }
    expect((await api.listSipServers({ limit: 100 })).total).toBe(3);
  });

  it('returns field errors for a bad SIP server', async () => {
    const { api } = createMock();
    const error = await rejection(
      api.createSipServer(
        {
          ...TEST_SERVER,
          domain: 'https://x',
          port: 70000,
          ca_pins: ['sha256:abc'],
          register_expires: 5,
        },
        'key-bad-server',
      ),
    );
    expect(error.status).toBe(422);
    expect(error.code).toBe('validation_failed');
    expect(error.fieldErrors.map((item) => item.field).sort()).toEqual([
      'ca_pins.0',
      'domain',
      'port',
      'register_expires',
    ]);
  });

  it('refuses to delete a SIP server in use', async () => {
    const { api } = createMock();
    const server = await api.getSipServer('srv_main');
    expect((await rejection(api.deleteSipServer(server.id, server.etag))).code).toBe(
      'sip_server_in_use',
    );
  });
});

describe('mock SIP accounts', () => {
  it('filters unassigned accounts and accounts of one server', async () => {
    const { api } = createMock();
    expect((await api.listSipAccounts({ unassigned: true })).total).toBe(2);
    expect((await api.listSipAccounts({ sip_server_id: 'srv_lab' })).total).toBe(1);
  });

  it('keeps every account static in stage 1', async () => {
    const { api } = createMock();
    const account = await api.getSipAccount('acc_ana');
    const error = await rejection(
      api.updateSipAccount(
        account.id,
        {
          sip_server_id: account.sip_server.id,
          user: account.user,
          auth_user: account.auth_user,
          display_name: account.display_name,
          call_display: account.call_display,
          credential_mode: 'edge',
        },
        account.etag,
      ),
    );
    expect(error.fieldErrors).toEqual([{ field: 'credential_mode', code: 'invalid' }]);
  });

  it('checks the account ETag when an assignment is added', async () => {
    const { api } = createMock();
    const error = await rejection(
      api.createAssignment(
        'acc_lisbon',
        { assignee: { type: 'user', id: 'usr_elena' } },
        'key-stale',
        '"stale"',
      ),
    );
    expect(error.status).toBe(412);
  });

  it('refuses a duplicate assignment', async () => {
    const { api } = createMock();
    const error = await rejection(
      api.createAssignment(
        'acc_ana',
        { assignee: { type: 'user', id: 'usr_ana' } },
        'key-a',
        (await api.getSipAccount('acc_ana')).etag,
      ),
    );
    expect(error.code).toBe('assignment_exists');
  });

  it('never returns a SIP password anywhere and audits its change as changed', async () => {
    const { api } = createMock();
    const secret = 'Zx9-never-echo-this-5Qw';
    const request: CreateSipAccountRequest = {
      sip_server_id: 'srv_lab',
      user: '9100',
      auth_user: '9100',
      display_name: 'Probe',
      call_display: null,
      credential_mode: 'static',
      password: secret,
    };
    const account = await api.createSipAccount(request, 'key-account');
    const updated = await api.updateSipAccount(
      account.id,
      { ...request, password: `${secret}-2` },
      account.etag,
    );
    const everything = JSON.stringify([
      account,
      updated,
      await api.listSipAccounts({ limit: 100 }),
      await allAudit(api),
      await api.getOverview(),
    ]);
    expect(everything).not.toContain(secret);
    expect(updated.password.set).toBe(true);
    expect(typeof updated.password.changed_at).toBe('string');
    const audit = (await api.listAudit({ period: '30d', limit: 10 })).items;
    expect(
      audit.some((entry) =>
        entry.details.diff.some((row) => row.field === 'password' && row.after === 'changed'),
      ),
    ).toBe(true);
  });
});
