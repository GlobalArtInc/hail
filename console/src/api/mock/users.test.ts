import { describe, expect, it } from 'vitest';
import type { CreateUserRequest } from '../contract';
import { allAudit, createMock, rejection } from '../../test/mockApi';
import { disableRefusal, revokeRefusal } from './engine';
import type { UserRecord } from './records';

function account(id: string, admin: boolean, status: UserRecord['status']): UserRecord {
  return {
    id,
    email: `${id}@example.com`,
    display_name: id,
    status,
    locked_until: null,
    must_change_password: false,
    attributes: {},
    created_at: '2026-11-12T10:15:00Z',
    password_changed_at: null,
    failed_attempts: 0,
    last_sign_in: null,
    admin,
    version: 1,
  };
}

describe('mock users', () => {
  it('searches by name and filters by status and group', async () => {
    const { api } = createMock();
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
  });

  it('refuses a duplicate e-mail', async () => {
    const { api } = createMock();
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
  });

  it("reorders a user's accounts only with exactly their assignments", async () => {
    const { api } = createMock();
    const detail = await api.getUser('usr_ana');
    const ids = detail.accounts.map((entry) => entry.assignment_id);
    expect(ids.length).toBeGreaterThan(1);
    const moved = detail.accounts[0]?.account.id ?? '';
    const accountTag = (await api.getSipAccount(moved)).etag;
    const orders = async (): Promise<number> =>
      (await allAudit(api)).filter((entry) => entry.action === 'account_order.updated').length;
    const subset = await rejection(
      api.setUserAccountOrder('usr_ana', { assignment_ids: ids.slice(0, 1) }, detail.etag),
    );
    expect(subset.problem).toMatchObject({
      status: 409,
      code: 'conflict',
      errors: [{ field: 'assignment_ids', code: 'invalid' }],
    });
    const twice = await rejection(
      api.setUserAccountOrder('usr_ana', { assignment_ids: [...ids, ids[0] ?? ''] }, detail.etag),
    );
    expect(twice.problem).toMatchObject({
      status: 422,
      errors: [{ field: `assignment_ids.${String(ids.length)}`, code: 'invalid' }],
    });
    const unchanged = await api.setUserAccountOrder(
      'usr_ana',
      { assignment_ids: ids },
      detail.etag,
    );
    expect(unchanged.etag).toBe(detail.etag);
    expect(await orders()).toBe(0);
    const reordered = await api.setUserAccountOrder(
      'usr_ana',
      { assignment_ids: [...ids].reverse() },
      detail.etag,
    );
    expect(reordered.accounts.map((entry) => entry.assignment_id)).toEqual([...ids].reverse());
    expect(reordered.etag).not.toBe(detail.etag);
    expect((await api.getSipAccount(moved)).etag).not.toBe(accountTag);
    expect(await orders()).toBe(1);
    expect(
      (await rejection(api.setUserAccountOrder('usr_ana', { assignment_ids: ids }, detail.etag)))
        .status,
    ).toBe(412);
    expect(
      (
        await rejection(
          api.setUserAccountOrder(
            'usr_ana',
            { assignment_ids: [...ids, ids[0] ?? ''] },
            detail.etag,
          ),
        )
      ).status,
    ).toBe(422);
  });

  it('never returns an admin-set user password anywhere', async () => {
    const { api } = createMock();
    const secret = 'Zx9-never-echo-this-5Qw';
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
      created,
      reset,
      await api.getUser(created.user.id),
      await allAudit(api),
      await api.getOverview(),
    ]);
    expect(everything).not.toContain(secret);
    expect(created.one_time_password).toBeNull();
  });

  it('generates a one-time password once and only when asked', async () => {
    const { api } = createMock();
    const generated = await api.createUser(
      {
        email: 'gen@example.com',
        display_name: 'Gen',
        group_ids: [],
        password: { mode: 'generate' },
      },
      'key-generated',
    );
    expect(generated.one_time_password).toMatch(/^[a-z2-9]{4}(-[a-z2-9]{4}){6}$/);
    expect(JSON.stringify(await api.getUser(generated.user.id))).not.toContain(
      generated.one_time_password ?? 'x',
    );
    expect(generated.user.must_change_password).toBe(true);
  });

  it('disabling a user revokes their devices; revoking twice changes nothing', async () => {
    const { api } = createMock();
    await api.disableUser('usr_ana');
    const devices = await api.listDevices({ user_id: 'usr_ana', limit: 10 });
    expect(devices.items.every((device) => device.status === 'revoked')).toBe(true);
    const again = await api.revokeDevice('dev_ana_mbp');
    const third = await api.revokeDevice('dev_ana_mbp');
    expect(third.revoked_at).toBe(again.revoked_at);
    expect(JSON.stringify((await api.getUser('usr_ana')).status)).toBe('"disabled"');
  });
});

describe('mock self-lockout protection', () => {
  it('refuses to disable the signed-in administrator', async () => {
    const { api } = createMock();
    const error = await rejection(api.disableUser('usr_rui'));
    expect(error).toMatchObject({ status: 409, code: 'cannot_disable_self' });
    expect((await api.getUser('usr_rui')).status).toBe('active');
  });

  it('refuses to disable the last active administrator', () => {
    const users = [
      account('actor', false, 'active'),
      account('last', true, 'active'),
      account('gone', true, 'disabled'),
    ];
    expect(disableRefusal(users, 'actor', 'last')).toBe('last_admin');
    expect(disableRefusal([...users, account('other', true, 'active')], 'actor', 'last')).toBe(
      null,
    );
    expect(disableRefusal(users, 'actor', 'gone')).toBe(null);
  });

  it("grants and removes the admin role, never one's own or the last one", async () => {
    const { api } = createMock();
    const roleEvents = async (): Promise<string[]> =>
      (await allAudit(api))
        .map((entry) => entry.action)
        .filter((action) => action.startsWith('user.role_'));
    const plain = await api.getUser('usr_ana');
    expect(plain.roles).toEqual([]);
    const granted = await api.grantAdminRole('usr_ana');
    expect(granted.roles).toEqual(['admin']);
    expect(granted.etag).not.toBe(plain.etag);
    expect((await api.grantAdminRole('usr_ana')).etag).toBe(granted.etag);
    const revoked = await api.revokeAdminRole('usr_ana');
    expect(revoked.roles).toEqual([]);
    expect((await api.revokeAdminRole('usr_ana')).etag).toBe(revoked.etag);
    expect(await roleEvents()).toEqual(['user.role_revoked', 'user.role_granted']);
    const session = await api.getSession();
    expect(await rejection(api.revokeAdminRole(session.admin.id))).toMatchObject({
      status: 409,
      code: 'cannot_revoke_self',
    });
    expect((await rejection(api.grantAdminRole('nobody'))).status).toBe(404);
    const users = [account('actor', false, 'active'), account('last', true, 'active')];
    expect(revokeRefusal(users, 'actor', 'last')).toBe('last_admin');
    expect(revokeRefusal(users, 'last', 'last')).toBe('cannot_revoke_self');
    expect(revokeRefusal([...users, account('other', true, 'active')], 'actor', 'last')).toBe(null);
  });

  it('unlocks a locked user without a password reset', async () => {
    const { api } = createMock();
    const unlocked = await api.unlockUser('usr_lena');
    expect(unlocked.locked_until).toBeNull();
    expect(unlocked.failed_attempts).toBe(0);
    expect((await api.listUsers({ status: 'locked' })).total).toBe(0);
  });
});

describe('mock idempotent creations', () => {
  const REQUEST: CreateUserRequest = {
    email: 'twice@example.com',
    display_name: 'Twice',
    group_ids: [],
    password: { mode: 'generate' },
  };

  it('replays a repeated creation without the one-time password', async () => {
    const { api } = createMock();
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
    const { api } = createMock();
    await api.createGroup({ name: 'Once' }, 'key-once');
    const error = await rejection(api.createGroup({ name: 'Other' }, 'key-once'));
    expect(error).toMatchObject({ status: 409, code: 'idempotency_conflict' });
  });
});

describe('mock sign-in', () => {
  it('maps credentials to the outcomes of the sign-in screen', async () => {
    const { api } = createMock();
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
