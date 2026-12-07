import { describe, expect, it } from 'vitest';
import type { PolicyLayerInput } from '../contract';
import { createMock, rejection } from '../../test/mockApi';
import { methodDisableRefusal } from './engine';
import type { MethodRecord } from './records';

function method(id: string, enabled: boolean): MethodRecord {
  const settings = { min_length: 12, lockout_after: 5, lockout_minutes: 15 };
  return { id, label: id, enabled, position: 1, settings, version: 1 };
}

describe('mock sign-in methods', () => {
  it('keeps the last enabled sign-in method on', async () => {
    const { api } = createMock();
    const [method] = (await api.listAuthMethods()).items;
    expect(method).toBeDefined();
    const error = await rejection(
      api.updateAuthMethod('local', { enabled: false }, method?.etag ?? ''),
    );
    expect(error).toMatchObject({ status: 409, code: 'last_auth_method' });
  });

  it('keeps the method the console signs in through on, checking the last method first', () => {
    const local = method('local', true);
    expect(methodDisableRefusal([local], 'local')).toBe('last_auth_method');
    expect(methodDisableRefusal([local, method('corp', true)], 'local')).toBe(
      'console_sign_in_method',
    );
    expect(methodDisableRefusal([local, method('corp', true)], 'corp')).toBe(null);
    expect(methodDisableRefusal([method('local', false), method('corp', true)], 'corp')).toBe(
      'last_auth_method',
    );
    expect(methodDisableRefusal([method('local', false), method('corp', true)], 'local')).toBe(
      null,
    );
  });
});

describe('mock policy merge', () => {
  it('seeds group and user layers', async () => {
    const { api } = createMock();
    expect(
      (await api.getPolicy({ type: 'group', id: 'grp_sales' })).settings.offline_grace_days,
    ).toBe(14);
    expect((await api.getPolicy({ type: 'user', id: 'usr_ana' })).settings.max_accounts).toBe(3);
  });

  it('shows the default the profile delivers when no layer sets manual accounts', async () => {
    const { api } = createMock();
    const org = await api.getPolicy({ type: 'org' });
    const input: PolicyLayerInput = { settings: {}, locked_keys: [] };
    const saved = await api.putPolicy({ type: 'org' }, input, org.etag);
    expect(saved.effective.manual_accounts).toEqual({
      value: 'allow',
      source: { type: 'default' },
      locked_by: null,
    });
  });

  it('reports a change to a locked key as ignored and keeps the locked value', async () => {
    const { api } = createMock();
    const layer = await api.getPolicy({ type: 'group', id: 'grp_support' });
    const input: PolicyLayerInput = { settings: { srtp_required: false }, locked_keys: [] };
    const saved = await api.putPolicy({ type: 'group', id: 'grp_support' }, input, layer.etag);
    expect(saved.ignored).toEqual([{ key: 'srtp_required', locked_by: { type: 'org' } }]);
    expect(saved.effective.srtp_required.value).toBe(true);
    expect(saved.effective.srtp_required.locked_by).toEqual({ type: 'org' });
  });

  it('lets a lower layer override unlocked keys and shows the source', async () => {
    const { api } = createMock();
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
    const { api } = createMock();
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
    const { api } = createMock();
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

  it('sets no limit on accounts as an explicit override of 0', async () => {
    const { api } = createMock();
    const layer = await api.getPolicy({ type: 'user', id: 'usr_ana' });
    const saved = await api.putPolicy(
      { type: 'user', id: 'usr_ana' },
      { settings: { max_accounts: 0 }, locked_keys: [] },
      layer.etag,
    );
    expect(saved.effective.max_accounts).toMatchObject({
      value: 0,
      source: { type: 'user', name: 'Ana Ribeiro' },
    });
    expect((await api.getPolicy({ type: 'org' })).effective.max_accounts.value).toBe(0);
  });

  it('rejects a stale policy ETag', async () => {
    const { api } = createMock();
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
