import { describe, expect, it } from 'vitest';
import { createMock, rejection } from '../../test/mockApi';

describe('mock groups', () => {
  it('refuses a duplicate group name, ignoring case', async () => {
    const { api } = createMock();
    const group = await rejection(api.createGroup({ name: 'SALES' }, 'key-dup-group'));
    expect(group.code).toBe('group_name_taken');
  });

  it('enforces If-Match: stale 412, empty 428, current succeeds', async () => {
    const { api } = createMock();
    const group = await api.getGroup('grp_night');
    expect((await rejection(api.updateGroup(group.id, { name: 'N' }, '"old"'))).status).toBe(412);
    expect((await rejection(api.updateGroup(group.id, { name: 'N' }, ''))).status).toBe(428);
    const renamed = await api.updateGroup(group.id, { name: 'Late shift' }, group.etag);
    expect(renamed.etag).not.toBe(group.etag);
    expect((await rejection(api.updateGroup(group.id, { name: 'Again' }, group.etag))).status).toBe(
      412,
    );
  });

  it('deleting a group removes its assignments, policy and memberships', async () => {
    const { api } = createMock();
    const group = await api.getGroup('grp_sales');
    await api.deleteGroup(group.id, group.etag);
    expect((await rejection(api.getGroup('grp_sales'))).status).toBe(404);
    expect((await api.getUser('usr_ana')).accounts).toHaveLength(1);
    expect((await rejection(api.getPolicy({ type: 'group', id: 'grp_sales' }))).status).toBe(404);
  });
});
