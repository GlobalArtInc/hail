import { describe, expect, it } from 'vitest';
import { isApiError } from './errors';
import type {
  AuditEntry,
  CreateSipAccountRequest,
  CreateUserRequest,
  Page,
  PolicyLayerInput,
  SipServerFields,
} from './contract';
import { MockAdminApi } from './mock/MockAdminApi';
import type { Scenario } from './mock/MockAdminApi';

function create(scenario: Scenario = 'default', devMode = false) {
  const state = { scenario, devMode };
  const api = new MockAdminApi({
    latencyMs: 0,
    scenario: () => state.scenario,
    devMode: () => state.devMode,
  });
  return { api, state };
}

async function rejection(promise: Promise<unknown>) {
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

async function allAudit(api: MockAdminApi): Promise<AuditEntry[]> {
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

const SERVER: SipServerFields = {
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

describe('mock data', () => {
  it('is the deterministic example organisation of the mockups', async () => {
    const { api } = create();
    expect((await api.listUsers({ limit: 100 })).total).toBe(12);
    expect((await api.listGroups({ limit: 100 })).total).toBe(5);
    expect((await api.listSipServers({ limit: 100 })).total).toBe(3);
    expect((await api.listSipAccounts({ limit: 100 })).total).toBe(14);
    expect((await api.listDevices({ limit: 100 })).total).toBe(6);
    expect((await allAudit(api)).length).toBe(199);
    expect((await allAudit(create('default', true).api)).length).toBe(200);
    expect(JSON.stringify(await create().api.getOverview())).toBe(
      JSON.stringify(await create().api.getOverview()),
    );
  });

  it('seeds every layer of policy and every server with valid fields', async () => {
    const { api } = create();
    for (const server of (await api.listSipServers({ limit: 100 })).items) {
      const full = await api.getSipServer(server.id);
      await api.updateSipServer(full.id, full, full.etag);
    }
    expect(
      (await api.getPolicy({ type: 'group', id: 'grp_sales' })).settings.offline_grace_days,
    ).toBe(14);
    expect((await api.getPolicy({ type: 'user', id: 'usr_ana' })).settings.max_accounts).toBe(3);
  });
});

describe('lists', () => {
  it('pages with opaque cursors and rejects a broken cursor', async () => {
    const { api } = create();
    const first = await api.listUsers({ limit: 5 });
    expect(first.items).toHaveLength(5);
    expect(first.next_cursor).not.toBeNull();
    const second = await api.listUsers({ limit: 5, cursor: first.next_cursor ?? '' });
    expect(second.items[0]?.id).not.toBe(first.items[0]?.id);
    const last = await api.listUsers({ limit: 5, cursor: second.next_cursor ?? '' });
    expect(last.items).toHaveLength(2);
    expect(last.next_cursor).toBeNull();
    const error = await rejection(api.listUsers({ cursor: '%%%' }));
    expect(error.status).toBe(422);
    expect(error.fieldErrors).toEqual([{ field: 'cursor', code: 'invalid' }]);
  });

  it('searches and filters', async () => {
    const { api } = create();
    expect((await api.listUsers({ q: 'RIBEIRO' })).items.map((user) => user.id)).toEqual([
      'usr_ana',
    ]);
    expect((await api.listUsers({ status: 'locked' })).items.map((user) => user.id)).toEqual([
      'usr_lena',
    ]);
    expect((await api.listUsers({ status: 'disabled' })).items.map((user) => user.id)).toEqual([
      'usr_kwame',
    ]);
    expect((await api.listUsers({ group_id: 'grp_finance' })).total).toBe(1);
    expect((await api.listSipAccounts({ unassigned: true })).total).toBe(2);
    expect((await api.listSipAccounts({ sip_server_id: 'srv_lab' })).total).toBe(1);
    expect((await api.listDevices({ status: 'revoked' })).total).toBe(1);
    expect(
      (await api.listAudit({ period: '30d', category: 'devices', limit: 100 })).items.every(
        (entry) => entry.action.startsWith('device.'),
      ),
    ).toBe(true);
    expect(
      (await api.listAudit({ period: '30d', result: 'fail', limit: 100 })).items.every(
        (entry) => entry.result === 'fail',
      ),
    ).toBe(true);
  });

  it('narrows the audit log by period relative to the server clock', async () => {
    const { api } = create();
    const day = await api.listAudit({ period: '24h', limit: 100 });
    const week = await api.listAudit({ period: '7d', limit: 100 });
    expect(day.items.length).toBeLessThan(week.items.length);
    expect(day.total).toBeNull();
  });
});

describe('scenarios', () => {
  it('fails reads with a problem that carries code and request id', async () => {
    const { api } = create('error');
    const error = await rejection(api.listUsers({}));
    expect(error.problem).toMatchObject({
      status: 503,
      code: 'service_unavailable',
      request_id: '01JDZ4M2Q8',
    });
  });

  it('never settles in the loading scenario', async () => {
    const { api } = create('loading');
    const outcome = await Promise.race([
      api.getOverview().then(() => 'settled'),
      new Promise((resolve) => {
        setTimeout(() => {
          resolve('pending');
        }, 30);
      }),
    ]);
    expect(outcome).toBe('pending');
  });

  it('returns nothing in the empty scenario and still accepts writes', async () => {
    const { api } = create('empty');
    expect((await api.listUsers({})).total).toBe(0);
    expect((await api.getOverview()).setup.sip_server).toBe(false);
    await api.createSipServer(SERVER, 'key-server');
    expect((await api.listSipServers({})).total).toBe(1);
  });

  it('fails writes in the save-error scenario with a conflict', async () => {
    const { api } = create('save_error');
    const error = await rejection(api.createGroup({ name: 'X' }, 'key-group'));
    expect(error.problem).toMatchObject({ status: 409, code: 'conflict' });
  });
});

describe('validation and conflicts', () => {
  it('returns field errors for a bad SIP server', async () => {
    const { api } = create();
    const error = await rejection(
      api.createSipServer(
        {
          ...SERVER,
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

  it('refuses a duplicate e-mail and a duplicate group name', async () => {
    const { api } = create();
    const email = await rejection(
      api.createUser(
        {
          email: 'Ana.Ribeiro@example.com',
          display_name: 'X',
          group_ids: [],
          password: { mode: 'generate' },
        },
        'key-dup-user',
      ),
    );
    expect(email).toMatchObject({ status: 409, code: 'email_taken' });
    const group = await rejection(api.createGroup({ name: 'SALES' }, 'key-dup-group'));
    expect(group.code).toBe('group_name_taken');
  });

  it('enforces If-Match: stale 412, empty 428, current succeeds', async () => {
    const { api } = create();
    const group = await api.getGroup('grp_night');
    expect((await rejection(api.updateGroup(group.id, { name: 'N' }, '"old"'))).status).toBe(412);
    expect((await rejection(api.updateGroup(group.id, { name: 'N' }, ''))).status).toBe(428);
    const renamed = await api.updateGroup(group.id, { name: 'Late shift' }, group.etag);
    expect(renamed.etag).not.toBe(group.etag);
    expect((await rejection(api.updateGroup(group.id, { name: 'Again' }, group.etag))).status).toBe(
      412,
    );
  });

  it('keeps the last enabled sign-in method on', async () => {
    const { api } = create();
    const [method] = (await api.listAuthMethods()).items;
    expect(method).toBeDefined();
    const error = await rejection(
      api.updateAuthMethod('local', { enabled: false }, method?.etag ?? ''),
    );
    expect(error).toMatchObject({ status: 409, code: 'last_auth_method' });
  });

  it('refuses to delete a SIP server in use and a duplicate assignment', async () => {
    const { api } = create();
    const server = await api.getSipServer('srv_main');
    expect((await rejection(api.deleteSipServer(server.id, server.etag))).code).toBe(
      'sip_server_in_use',
    );
    expect(
      (
        await rejection(
          api.createAssignment(
            'acc_ana',
            { assignee: { type: 'user', id: 'usr_ana' } },
            'key-assignment',
          ),
        )
      ).code,
    ).toBe('assignment_exists');
  });

  it("reorders a user's accounts only with exactly their assignments", async () => {
    const { api } = create();
    const detail = await api.getUser('usr_ana');
    const ids = detail.accounts.map((entry) => entry.assignment_id);
    expect(
      (await rejection(api.setUserAccountOrder('usr_ana', { assignment_ids: ids.slice(0, 1) })))
        .status,
    ).toBe(422);
    const reordered = await api.setUserAccountOrder('usr_ana', {
      assignment_ids: [...ids].reverse(),
    });
    expect(reordered.accounts.map((entry) => entry.assignment_id)).toEqual([...ids].reverse());
  });
});

describe('secrets', () => {
  it('never returns a SIP password or an admin-set user password anywhere', async () => {
    const { api } = create();
    const secret = 'Zx9-never-echo-this-5Qw';
    const request: CreateSipAccountRequest = {
      sip_server_id: 'srv_lab',
      user: '9100',
      auth_user: '9100',
      display_name: 'Probe',
      call_display: null,
      password: secret,
    };
    const account = await api.createSipAccount(request, 'key-account');
    const updated = await api.updateSipAccount(
      account.id,
      { ...request, password: `${secret}-2` },
      account.etag,
    );
    const created = await api.createUser(
      {
        email: 'probe@example.com',
        display_name: 'Probe User',
        group_ids: [],
        password: { mode: 'set', value: `${secret}-user` },
      },
      'key-probe-user',
    );
    const reset = await api.resetUserPassword(created.user.id, {
      password: { mode: 'set', value: `${secret}-reset` },
      must_change: true,
      sign_out_devices: false,
    });
    const everything = JSON.stringify([
      account,
      updated,
      created,
      reset,
      await api.listSipAccounts({ limit: 100 }),
      await api.getUser(created.user.id),
      await allAudit(api),
      await api.getOverview(),
    ]);
    expect(everything).not.toContain(secret);
    expect(updated.password.set).toBe(true);
    expect(typeof updated.password.changed_at).toBe('string');
    expect(created.one_time_password).toBeNull();
    const audit = (await api.listAudit({ period: '30d', limit: 10 })).items;
    expect(
      audit.some((entry) =>
        entry.details.diff.some((row) => row.field === 'password' && row.after === 'changed'),
      ),
    ).toBe(true);
  });

  it('generates a one-time password once and only when asked', async () => {
    const { api } = create();
    const generated = await api.createUser(
      {
        email: 'gen@example.com',
        display_name: 'Gen',
        group_ids: [],
        password: { mode: 'generate' },
      },
      'key-generated',
    );
    expect(generated.one_time_password).toMatch(/^\S{4}(-\S{4}){3}$/);
    expect(JSON.stringify(await api.getUser(generated.user.id))).not.toContain(
      generated.one_time_password ?? 'x',
    );
    expect(generated.user.must_change_password).toBe(true);
  });
});

describe('idempotent creations', () => {
  const REQUEST: CreateUserRequest = {
    email: 'twice@example.com',
    display_name: 'Twice',
    group_ids: [],
    password: { mode: 'generate' },
  };

  it('replays a repeated creation without the one-time password', async () => {
    const { api } = create();
    const first = await api.createUser(REQUEST, 'key-twice');
    const again = await api.createUser(REQUEST, 'key-twice');
    expect(first.one_time_password).not.toBeNull();
    expect(first.password_unavailable).toBe(false);
    expect(again.user.id).toBe(first.user.id);
    expect(again.one_time_password).toBeNull();
    expect(again.password_unavailable).toBe(true);
    expect((await api.listUsers({ q: 'twice' })).total).toBe(1);
  });

  it('refuses the same key with another body', async () => {
    const { api } = create();
    await api.createGroup({ name: 'Once' }, 'key-once');
    const error = await rejection(api.createGroup({ name: 'Other' }, 'key-once'));
    expect(error).toMatchObject({ status: 409, code: 'idempotency_conflict' });
  });
});

describe('side effects', () => {
  it('disabling a user revokes their devices; revoking twice changes nothing', async () => {
    const { api } = create();
    await api.disableUser('usr_ana');
    const devices = await api.listDevices({ user_id: 'usr_ana', limit: 10 });
    expect(devices.items.every((device) => device.status === 'revoked')).toBe(true);
    const again = await api.revokeDevice('dev_ana_mbp');
    const third = await api.revokeDevice('dev_ana_mbp');
    expect(third.revoked_at).toBe(again.revoked_at);
    expect(JSON.stringify((await api.getUser('usr_ana')).status)).toBe('"disabled"');
  });

  it('deleting a group removes its assignments, policy and memberships', async () => {
    const { api } = create();
    const group = await api.getGroup('grp_sales');
    await api.deleteGroup(group.id, group.etag);
    expect((await rejection(api.getGroup('grp_sales'))).status).toBe(404);
    expect((await api.getUser('usr_ana')).accounts).toHaveLength(1);
    expect((await rejection(api.getPolicy({ type: 'group', id: 'grp_sales' }))).status).toBe(404);
  });
});

describe('policy merge', () => {
  it('reports a change to a locked key as ignored and keeps the locked value', async () => {
    const { api } = create();
    const layer = await api.getPolicy({ type: 'group', id: 'grp_support' });
    const input: PolicyLayerInput = { settings: { srtp_required: false }, locked_keys: [] };
    const saved = await api.putPolicy({ type: 'group', id: 'grp_support' }, input, layer.etag);
    expect(saved.ignored).toEqual([{ key: 'srtp_required', locked_by: { type: 'org' } }]);
    expect(saved.effective.srtp_required.value).toBe(true);
    expect(saved.effective.srtp_required.locked_by).toEqual({ type: 'org' });
  });

  it('lets a lower layer override unlocked keys and shows the source', async () => {
    const { api } = create();
    const layer = await api.getPolicy({ type: 'user', id: 'usr_ana' });
    expect(layer.effective.offline_grace_days).toMatchObject({
      value: 14,
      source: { type: 'group', name: 'Sales' },
    });
    expect(layer.effective.max_accounts).toMatchObject({
      value: 3,
      source: { type: 'user', name: 'Ana Ribeiro' },
    });
    expect(layer.effective.session_lifetime_days.source).toEqual({ type: 'default' });
  });

  it('orders groups by name byte by byte, so a lower-case name wins over an upper-case one', async () => {
    const { api } = create();
    const alpha = await api.createGroup({ name: 'alpha' }, 'key-alpha');
    const zulu = await api.createGroup({ name: 'Zulu' }, 'key-zulu');
    for (const group of [alpha, zulu]) {
      await api.addGroupMember(group.id, 'usr_daniel');
    }
    const setGrace = async (id: string, days: number): Promise<void> => {
      const layer = await api.getPolicy({ type: 'group', id });
      await api.putPolicy(
        { type: 'group', id },
        { settings: { offline_grace_days: days }, locked_keys: [] },
        layer.etag,
      );
    };
    await setGrace(alpha.id, 21);
    await setGrace(zulu.id, 28);
    const merged = await api.getPolicy({ type: 'user', id: 'usr_daniel' });
    expect(merged.effective.offline_grace_days).toMatchObject({
      value: 21,
      source: { type: 'group', name: 'alpha' },
    });
  });

  it('previews a draft without saving it and rejects invalid values', async () => {
    const { api } = create();
    const draft: PolicyLayerInput = {
      settings: { offline_grace_days: 30 },
      locked_keys: ['offline_grace_days'],
    };
    const preview = await api.previewPolicy({ type: 'org' }, draft);
    expect(preview.effective.offline_grace_days).toMatchObject({
      value: 30,
      locked_by: { type: 'org' },
    });
    expect((await api.getPolicy({ type: 'org' })).effective.offline_grace_days.value).toBe(7);
    const error = await rejection(
      api.previewPolicy({ type: 'org' }, { settings: { offline_grace_days: 0 }, locked_keys: [] }),
    );
    expect(error.fieldErrors).toEqual([{ field: 'offline_grace_days', code: 'out_of_range' }]);
  });

  it('rejects a stale policy ETag', async () => {
    const { api } = create();
    const layer = await api.getPolicy({ type: 'org' });
    await api.putPolicy({ type: 'org' }, { settings: {}, locked_keys: [] }, layer.etag);
    expect(
      (
        await rejection(
          api.putPolicy({ type: 'org' }, { settings: {}, locked_keys: [] }, layer.etag),
        )
      ).status,
    ).toBe(412);
  });
});

describe('sign-in', () => {
  it('maps credentials to the outcomes of the sign-in screen', async () => {
    const { api } = create();
    expect((await rejection(api.signIn({ username: 'a', password: 'wrong' }))).code).toBe(
      'invalid_credentials',
    );
    expect(
      (await rejection(api.signIn({ username: 'locked', password: 'x' }))).problem
        .retry_after_seconds,
    ).toBe(900);
    expect((await rejection(api.signIn({ username: 'change', password: 'x' }))).code).toBe(
      'password_change_required',
    );
    expect((await api.signIn({ username: 'rui', password: 'good' })).admin.roles).toEqual([
      'admin',
    ]);
    await api.signOut();
    expect((await rejection(api.getSession())).status).toBe(401);
    expect((await rejection(api.listUsers({}))).code).toBe('unauthenticated');
  });
});
