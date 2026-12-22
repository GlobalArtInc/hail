import { describe, expect, it, vi } from 'vitest';
import { isApiError } from './errors';
import { HttpAdminApi } from './http/HttpAdminApi';
import type { Session, SipServerFields } from './contract';

interface Recorded {
  url: string;
  method: string;
  headers: Headers;
  body: string | null;
  image: Blob | null;
}

const SESSION: Session = {
  admin: { id: 'u1', email: 'a@example.com', display_name: 'A', roles: ['admin'] },
  csrf_token: 'csrf-1',
  dev_mode: false,
  organisation_name: 'Org',
  server: { version: '1', address: 'h.example.com' },
};

const FIELDS: SipServerFields = {
  label: 'Main',
  domain: 'pbx.example.com',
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

function json(status: number, body: unknown, contentType = 'application/json'): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': contentType } });
}

function build(respond: (request: Recorded) => Response | Promise<Response>) {
  const calls: Recorded[] = [];
  const fetcher = vi.fn((input: RequestInfo | URL, init?: RequestInit) => {
    const recorded: Recorded = {
      url: input instanceof Request ? input.url : input.toString(),
      method: init?.method ?? 'GET',
      headers: new Headers(init?.headers),
      body: typeof init?.body === 'string' ? init.body : null,
      image: init?.body instanceof Blob ? init.body : null,
    };
    calls.push(recorded);
    return Promise.resolve(respond(recorded));
  });
  const navigate = vi.fn();
  const api = new HttpAdminApi({ fetch: fetcher, navigate });
  return { api, calls, navigate };
}

describe('HttpAdminApi requests', () => {
  it('sends reads without a CSRF token and drops empty query values', async () => {
    const { api, calls } = build(() => json(200, { items: [], next_cursor: null, total: 0 }));
    await api.listUsers({ q: '', status: 'locked', limit: 10 });
    expect(calls).toHaveLength(1);
    expect(calls[0]?.url).toBe('/api/v1/admin/users?status=locked&limit=10');
    expect(calls[0]?.method).toBe('GET');
    expect(calls[0]?.headers.get('X-CSRF-Token')).toBeNull();
    expect(calls[0]?.headers.get('Accept')).toContain('application/json');
  });

  it('reads the CSRF token once and sends it on every unsafe request', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session') ? json(200, SESSION) : json(200, { id: 'g1' }),
    );
    await api.updateGroup('g1', { name: 'N' }, '"etag-1"');
    await api.deleteGroup('g1', '"etag-1"');
    expect(calls.map((call) => `${call.method} ${call.url}`)).toEqual([
      'GET /api/v1/admin/session',
      'PATCH /api/v1/admin/groups/g1',
      'DELETE /api/v1/admin/groups/g1',
    ]);
    expect(calls[1]?.headers.get('X-CSRF-Token')).toBe('csrf-1');
    expect(calls[2]?.headers.get('X-CSRF-Token')).toBe('csrf-1');
  });

  it('sends If-Match for edits and Idempotency-Key only for creations', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session') ? json(200, SESSION) : json(200, {}),
    );
    await api.createGroup({ name: 'N' }, 'key-1');
    await api.updateSipServer('s1', FIELDS, '"v3"');
    await api.revokeDevice('d1');
    const [, create, update, revoke] = calls;
    expect(create?.headers.get('Idempotency-Key')).toBe('key-1');
    expect(create?.headers.get('If-Match')).toBeNull();
    expect(create?.headers.get('Content-Type')).toBe('application/json');
    expect(update?.method).toBe('PUT');
    expect(update?.headers.get('If-Match')).toBe('"v3"');
    expect(update?.headers.get('Idempotency-Key')).toBeNull();
    expect(revoke?.method).toBe('POST');
    expect(revoke?.url).toBe('/api/v1/admin/devices/d1/revoke');
    expect(revoke?.body).toBeNull();
  });

  it('encodes path segments and builds the policy routes', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session') ? json(200, SESSION) : json(200, {}),
    );
    await api.getUser('a/b c');
    await api.getPolicy({ type: 'org' });
    await api.getPolicy({ type: 'group', id: 'g 1' });
    await api.previewPolicy({ type: 'user', id: 'u1' }, { settings: {}, locked_keys: [] });
    await api.putPolicy({ type: 'org' }, { settings: {}, locked_keys: [] }, '"p"');
    await api.addGroupMember('g1', 'u1');
    expect(calls.map((call) => `${call.method} ${call.url}`)).toEqual([
      'GET /api/v1/admin/users/a%2Fb%20c',
      'GET /api/v1/admin/policies/org',
      'GET /api/v1/admin/policies/groups/g%201',
      'GET /api/v1/admin/session',
      'POST /api/v1/admin/policies/users/u1/preview',
      'PUT /api/v1/admin/policies/org',
      'PUT /api/v1/admin/groups/g1/members/u1',
    ]);
  });

  it('returns nothing for 204 and signs out through the session route', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session') ? json(200, SESSION) : new Response(null, { status: 204 }),
    );
    await expect(api.deleteSipAccount('a1', '"v1"')).resolves.toBeUndefined();
    await api.signOut();
    expect(calls.at(-1)?.url).toBe('/api/v1/admin/session/sign-out');
  });
});

describe('HttpAdminApi errors', () => {
  it('turns a problem response into a typed error with code, request id and field errors', async () => {
    const { api } = build(() =>
      json(
        422,
        {
          type: 'about:blank',
          title: 'Invalid',
          status: 422,
          code: 'validation_failed',
          request_id: 'R9',
          errors: [{ field: 'domain', code: 'invalid' }, { nonsense: true }],
        },
        'application/problem+json',
      ),
    );
    const error = await api.getSipServer('s1').catch((caught: unknown) => caught);
    expect(isApiError(error)).toBe(true);
    if (!isApiError(error)) {
      return;
    }
    expect(error.status).toBe(422);
    expect(error.code).toBe('validation_failed');
    expect(error.requestId).toBe('R9');
    expect(error.fieldErrors).toEqual([{ field: 'domain', code: 'invalid' }]);
  });

  it('reports a success without a JSON body as a broken response', async () => {
    const { api } = build(() => new Response('<html>ok</html>', { status: 200 }));
    const error = await api.getOverview().catch((caught: unknown) => caught);
    expect(isApiError(error) && error.problem).toMatchObject({
      status: 200,
      code: 'invalid_response',
    });
  });

  it('reports an unreachable or broken discovery document', async () => {
    const offline = new HttpAdminApi({ fetch: () => Promise.reject(new TypeError('offline')) });
    await expect(offline.getSignInInfo()).rejects.toMatchObject({ code: 'network_error' });
    const { api } = build(() => json(200, { issuer: 'not a url', name: 'Org' }));
    await expect(api.getSignInInfo()).rejects.toMatchObject({ code: 'invalid_response' });
  });

  it('does not trust an error body that is not a problem', async () => {
    const { api } = build(() => new Response('<html>bad gateway</html>', { status: 502 }));
    const error = await api.getOverview().catch((caught: unknown) => caught);
    expect(isApiError(error) && error.problem).toMatchObject({
      status: 502,
      code: 'unparseable_error',
    });
  });

  it('reports a network failure as status 0', async () => {
    const offline: typeof fetch = () => Promise.reject(new TypeError('offline'));
    const api = new HttpAdminApi({ fetch: offline });
    const error = await api.getOverview().catch((caught: unknown) => caught);
    expect(isApiError(error) && error.problem).toMatchObject({ status: 0, code: 'network_error' });
  });

  it('refuses an unsafe request when no CSRF token can be read', async () => {
    const { api, calls } = build(() =>
      json(401, { type: 'about:blank', status: 401, code: 'unauthenticated' }),
    );
    const error = await api.createGroup({ name: 'x' }, 'key-1').catch((caught: unknown) => caught);
    expect(isApiError(error) && error.code).toBe('unauthenticated');
    expect(calls.every((call) => call.method === 'GET')).toBe(true);
  });
});

describe('HttpAdminApi stale CSRF token', () => {
  const CSRF_PROBLEM = { type: 'about:blank', status: 403, code: 'csrf_invalid' };

  it('reads the session again and repeats the request once with the same key', async () => {
    let sessions = 0;
    let posts = 0;
    const { api, calls } = build((request) => {
      if (request.url.endsWith('/session')) {
        sessions += 1;
        return json(200, { ...SESSION, csrf_token: `csrf-${String(sessions)}` });
      }
      posts += 1;
      return posts === 1 ? json(403, CSRF_PROBLEM) : json(201, { id: 'g1' });
    });
    await expect(api.createGroup({ name: 'N' }, 'key-7')).resolves.toEqual({ id: 'g1' });
    expect(calls.map((call) => `${call.method} ${call.url}`)).toEqual([
      'GET /api/v1/admin/session',
      'POST /api/v1/admin/groups',
      'GET /api/v1/admin/session',
      'POST /api/v1/admin/groups',
    ]);
    expect(calls[1]?.headers.get('X-CSRF-Token')).toBe('csrf-1');
    expect(calls[3]?.headers.get('X-CSRF-Token')).toBe('csrf-2');
    expect(calls[1]?.headers.get('Idempotency-Key')).toBe('key-7');
    expect(calls[3]?.headers.get('Idempotency-Key')).toBe('key-7');
    expect(calls[3]?.body).toBe(calls[1]?.body);
  });

  it('repeats a refused picture upload with the same image', async () => {
    let sessions = 0;
    let puts = 0;
    const { api, calls } = build((request) => {
      if (request.url.endsWith('/session')) {
        sessions += 1;
        return json(200, { ...SESSION, csrf_token: `csrf-${String(sessions)}` });
      }
      puts += 1;
      return puts === 1 ? json(403, CSRF_PROBLEM) : json(200, { id: 'u1', avatar: 'h2' });
    });
    const image = new Blob(['jpeg'], { type: 'image/jpeg' });
    await expect(api.uploadUserAvatar('u1', image)).resolves.toMatchObject({ avatar: 'h2' });
    expect(calls.map((call) => `${call.method} ${call.url}`)).toEqual([
      'GET /api/v1/admin/session',
      'PUT /api/v1/admin/users/u1/avatar',
      'GET /api/v1/admin/session',
      'PUT /api/v1/admin/users/u1/avatar',
    ]);
    expect(calls[1]?.headers.get('X-CSRF-Token')).toBe('csrf-1');
    expect(calls[3]?.headers.get('X-CSRF-Token')).toBe('csrf-2');
    expect(calls[1]?.image).toBe(image);
    expect(calls[3]?.image).toBe(image);
  });

  it('gives up after the second refusal', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session') ? json(200, SESSION) : json(403, CSRF_PROBLEM),
    );
    const error = await api.createGroup({ name: 'N' }, 'key-8').catch((caught: unknown) => caught);
    expect(isApiError(error) && error.code).toBe('csrf_invalid');
    expect(calls.filter((call) => call.method === 'POST')).toHaveLength(2);
  });

  it('does not repeat a request refused for another reason', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session')
        ? json(200, SESSION)
        : json(403, { type: 'about:blank', status: 403, code: 'forbidden' }),
    );
    const error = await api
      .updateGroup('g1', { name: 'N' }, '"e"')
      .catch((caught: unknown) => caught);
    expect(isApiError(error) && error.code).toBe('forbidden');
    expect(calls.filter((call) => call.method === 'PATCH')).toHaveLength(1);
  });
});

describe('HttpAdminApi sign-in', () => {
  it('redirects to the server page instead of taking a password', async () => {
    const { api, navigate } = build(() =>
      json(401, {
        type: 'about:blank',
        status: 401,
        code: 'unauthenticated',
        sign_in_url: '/oauth/authorize?client_id=hail-console',
      }),
    );
    const expected = `${window.location.origin}/oauth/authorize?client_id=hail-console`;
    expect(api.signInMode).toBe('redirect');
    await api.redirectToSignIn();
    expect(navigate).toHaveBeenCalledWith(expected);
    const absolute = build(() =>
      json(401, {
        type: 'about:blank',
        status: 401,
        code: 'unauthenticated',
        sign_in_url: expected,
      }),
    );
    await absolute.api.redirectToSignIn();
    expect(absolute.navigate).toHaveBeenCalledWith(expected);
    await expect(api.signIn()).rejects.toMatchObject({ code: 'sign_in_uses_redirect' });
  });

  it('returns the current session without leaving when one exists', async () => {
    const { api, navigate } = build(() => json(200, SESSION));
    await expect(api.redirectToSignIn()).resolves.toEqual(SESSION);
    expect(navigate).not.toHaveBeenCalled();
  });

  it('follows a relative sign-in address as an absolute one on the same origin', async () => {
    const { api, navigate } = build(() =>
      json(401, {
        type: 'about:blank',
        status: 401,
        code: 'unauthenticated',
        sign_in_url: '/oauth/authorize?x=1',
      }),
    );
    await api.redirectToSignIn();
    expect(navigate).toHaveBeenCalledWith(`${window.location.origin}/oauth/authorize?x=1`);
  });

  it.each([
    'https://evil.example.net/oauth/authorize',
    '//evil.example/x',
    '/.//evil.example/x',
    '/a/..//evil.example',
    `${window.location.origin}//evil.example/x`,
    'javascript:alert(1)',
    '\\\\evil',
    '/\\evil',
    'data:text/html,hi',
    'data:',
    '',
  ])('refuses the sign-in address %j', async (address) => {
    const { api, navigate } = build(() =>
      json(401, {
        type: 'about:blank',
        status: 401,
        code: 'unauthenticated',
        sign_in_url: address,
      }),
    );
    await expect(api.redirectToSignIn()).rejects.toMatchObject({ code: 'unsafe_sign_in_url' });
    expect(navigate).not.toHaveBeenCalled();
  });

  it('reads the public facts of the sign-in page from discovery', async () => {
    const { api, calls } = build(() =>
      json(200, { issuer: 'https://hail.example.com', name: 'Example Corp', dev_mode: true }),
    );
    const info = await api.getSignInInfo();
    expect(calls[0]?.url).toBe('/.well-known/hail');
    expect(info).toEqual({
      organisation_name: 'Example Corp',
      dev_mode: true,
      server_address: 'hail.example.com',
      server_version: null,
    });
  });
});

describe('HttpAdminApi avatars', () => {
  it('puts the raw image with its content type and the CSRF token and returns the user', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session')
        ? json(200, SESSION)
        : json(200, { id: 'u 1', avatar: 'h1' }),
    );
    const image = new Blob(['jpeg'], { type: 'image/jpeg' });
    const received = await api.uploadUserAvatar('u 1', image);
    expect(received.avatar).toBe('h1');
    const put = calls[1];
    expect(`${put?.method ?? ''} ${put?.url ?? ''}`).toBe('PUT /api/v1/admin/users/u%201/avatar');
    expect(put?.headers.get('Content-Type')).toBe('image/jpeg');
    expect(put?.headers.get('X-CSRF-Token')).toBe('csrf-1');
    expect(put?.headers.get('If-Match')).toBeNull();
    expect(put?.image).toBe(image);
    expect(put?.body).toBeNull();
  });

  it('deletes the picture with the CSRF token and builds the image address', async () => {
    const { api, calls } = build((request) =>
      request.url.endsWith('/session') ? json(200, SESSION) : json(200, { id: 'u1' }),
    );
    await api.deleteUserAvatar('u1');
    expect(`${calls[1]?.method ?? ''} ${calls[1]?.url ?? ''}`).toBe(
      'DELETE /api/v1/admin/users/u1/avatar',
    );
    expect(calls[1]?.headers.get('X-CSRF-Token')).toBe('csrf-1');
    expect(api.userAvatarUrl('u1', 'h1/2')).toBe('/api/v1/admin/users/u1/avatar?v=h1%2F2');
  });

  it('turns the avatar problems into typed errors', async () => {
    const { api } = build((request) =>
      request.url.endsWith('/session')
        ? json(200, SESSION)
        : json(415, { type: 'about:blank', status: 415, code: 'avatar_unsupported_format' }),
    );
    const error = await api
      .uploadUserAvatar('u1', new Blob(['x'], { type: 'image/gif' }))
      .catch((caught: unknown) => caught);
    expect(isApiError(error) ? `${String(error.status)} ${error.code}` : 'not an ApiError').toBe(
      '415 avatar_unsupported_format',
    );
  });
});
