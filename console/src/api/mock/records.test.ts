import { describe, expect, it } from 'vitest';
import { createMock } from '../../test/mockApi';

describe('mock devices', () => {
  it('filters revoked devices', async () => {
    const { api } = createMock();
    expect((await api.listDevices({ status: 'revoked' })).total).toBe(1);
  });
});

describe('mock audit log', () => {
  it('filters by category and result', async () => {
    const { api } = createMock();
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

  it('narrows the log by period relative to the server clock and does not count it', async () => {
    const { api } = createMock();
    const day = await api.listAudit({ period: '24h', limit: 100 });
    const week = await api.listAudit({ period: '7d', limit: 100 });
    expect(day.items.length).toBeLessThan(week.items.length);
    expect(day.total).toBeNull();
  });
});
