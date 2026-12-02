import { describe, expect, it } from 'vitest';
import { TEST_SERVER, allAudit, createMock, rejection } from '../../test/mockApi';

describe('mock data', () => {
  it('is the deterministic example organisation of the mockups', async () => {
    const { api } = createMock();
    expect((await api.listUsers({ limit: 100 })).total).toBe(12);
    expect((await api.listGroups({ limit: 100 })).total).toBe(5);
    expect((await api.listSipServers({ limit: 100 })).total).toBe(3);
    expect((await api.listSipAccounts({ limit: 100 })).total).toBe(14);
    expect((await api.listDevices({ limit: 100 })).total).toBe(6);
    expect((await allAudit(api)).length).toBe(199);
    expect((await allAudit(createMock('default', true).api)).length).toBe(200);
    expect(JSON.stringify(await createMock().api.getOverview())).toBe(
      JSON.stringify(await createMock().api.getOverview()),
    );
  });

  it('pages with opaque cursors and rejects a broken cursor', async () => {
    const { api } = createMock();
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
});

describe('scenarios', () => {
  it('fails reads with a problem that carries code and request id', async () => {
    const { api } = createMock('error');
    const error = await rejection(api.listUsers({}));
    expect(error.problem).toMatchObject({
      status: 503,
      code: 'service_unavailable',
      request_id: '01JDZ4M2Q8',
    });
  });

  it('never settles in the loading scenario', async () => {
    const { api } = createMock('loading');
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
    const { api } = createMock('empty');
    expect((await api.listUsers({})).total).toBe(0);
    expect((await api.getOverview()).setup.sip_server).toBe(false);
    await api.createSipServer(TEST_SERVER, 'key-server');
    expect((await api.listSipServers({})).total).toBe(1);
  });

  it('fails writes in the save-error scenario with a conflict', async () => {
    const { api } = createMock('save_error');
    const error = await rejection(api.createGroup({ name: 'X' }, 'key-group'));
    expect(error.problem).toMatchObject({ status: 409, code: 'conflict' });
  });
});
