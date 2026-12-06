import { describe, expect, it, vi } from 'vitest';
import type { Session } from './contract';
import { isApiError } from './errors';
import { HttpAdminApi } from './http/HttpAdminApi';

interface Recorded {
  url: string;
  method: string;
  headers: Headers;
  credentials: RequestCredentials | undefined;
}

const SESSION: Session = {
  admin: { id: 'u1', email: 'a@example.com', display_name: 'A', roles: ['admin'] },
  csrf_token: 'csrf-1',
  dev_mode: false,
  organisation_name: 'Org',
  server: { version: '1', address: 'h.example.com' },
};

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/problem+json' },
  });
}

function problemBody(status: number, code: string): unknown {
  return { type: 'about:blank', status, code, request_id: 'R1' };
}

function build(respond: (request: Recorded) => Response) {
  const calls: Recorded[] = [];
  const fetcher = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const recorded: Recorded = {
      url: input instanceof Request ? input.url : input.toString(),
      method: init?.method ?? 'GET',
      headers: new Headers(init?.headers),
      credentials: init?.credentials,
    };
    calls.push(recorded);
    return Promise.resolve(respond(recorded));
  });
  return { api: new HttpAdminApi({ fetch: fetcher, navigate: vi.fn() }), calls };
}

function answerSession(request: Recorded, otherwise: Response): Response {
  return request.url.endsWith('/session') ? json(200, SESSION) : otherwise;
}

describe('HttpAdminApi optimistic concurrency', () => {
  it.each([
    [412, 'precondition_failed'],
    [428, 'precondition_required'],
  ])('surfaces %i as %s and sends the edit only once', async (status, code) => {
    const { api, calls } = build((request) =>
      answerSession(request, json(status, problemBody(status, code))),
    );
    const error = await api
      .updateUser('u1', { display_name: 'N' }, '"v1"')
      .catch((e: unknown) => e);
    expect(isApiError(error) && [error.status, error.code]).toEqual([status, code]);
    expect(calls.filter((call) => call.method === 'PATCH')).toHaveLength(1);
    expect(calls.find((call) => call.method === 'PATCH')?.headers.get('If-Match')).toBe('"v1"');
  });
});

describe('HttpAdminApi session errors', () => {
  it('passes a 401 on an action through without following any address', async () => {
    const { api, calls } = build((request) =>
      answerSession(request, json(401, problemBody(401, 'unauthenticated'))),
    );
    const error = await api.disableUser('u1').catch((e: unknown) => e);
    expect(isApiError(error) && error.status).toBe(401);
    expect(calls.filter((call) => call.method === 'POST')).toHaveLength(1);
  });

  it('passes a 403 forbidden through as it is', async () => {
    const { api } = build(() => json(403, problemBody(403, 'forbidden')));
    const error = await api.getSession().catch((e: unknown) => e);
    expect(isApiError(error) && [error.status, error.code]).toEqual([403, 'forbidden']);
  });

  it('forgets the CSRF token on sign-out and reads a fresh one for the next change', async () => {
    const { api, calls } = build((request) =>
      answerSession(request, new Response(null, { status: 204 })),
    );
    await api.addGroupMember('g1', 'u1');
    await api.signOut();
    await api.addGroupMember('g1', 'u1');
    expect(
      calls.filter((call) => call.url.endsWith('/session') && call.method === 'GET'),
    ).toHaveLength(2);
  });
});

describe('HttpAdminApi every request', () => {
  it('uses the session cookie only: same-origin credentials and no Authorization header', async () => {
    const { api, calls } = build((request) =>
      answerSession(
        request,
        new Response(JSON.stringify({ items: [], next_cursor: null, total: 0 }), { status: 200 }),
      ),
    );
    await api.listGroups({ limit: 5 });
    await api.createGroup({ name: 'N' }, 'k');
    await api.getSession();
    expect(calls.length).toBeGreaterThanOrEqual(3);
    for (const call of calls) {
      expect(call.credentials).toBe('same-origin');
      expect(call.headers.get('Authorization')).toBeNull();
    }
  });

  it('asks for the next page with the cursor the server gave', async () => {
    const { api, calls } = build(
      () =>
        new Response(JSON.stringify({ items: [], next_cursor: 'c2', total: 40 }), { status: 200 }),
    );
    const page = await api.listUsers({ limit: 25, cursor: 'c1' });
    expect(page.next_cursor).toBe('c2');
    expect(calls[0]?.url).toBe('/api/v1/admin/users?limit=25&cursor=c1');
  });
});
