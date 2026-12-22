import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import type { AdminApi } from './adminApi';
import { ApiError, parseProblem } from './errors';
import { HttpAdminApi } from './http/HttpAdminApi';
import { MockAdminApi } from './mock/MockAdminApi';

type Operation = Exclude<keyof AdminApi, 'signInMode'>;

const OPERATIONS = [
  'getSignInInfo',
  'getSession',
  'signIn',
  'changeInitialPassword',
  'redirectToSignIn',
  'signOut',
  'getOverview',
  'listUsers',
  'createUser',
  'getUser',
  'updateUser',
  'disableUser',
  'enableUser',
  'unlockUser',
  'resetUserPassword',
  'setUserAccountOrder',
  'grantAdminRole',
  'revokeAdminRole',
  'uploadUserAvatar',
  'deleteUserAvatar',
  'userAvatarUrl',
  'listGroups',
  'createGroup',
  'getGroup',
  'updateGroup',
  'deleteGroup',
  'listGroupMembers',
  'addGroupMember',
  'removeGroupMember',
  'listSipServers',
  'createSipServer',
  'getSipServer',
  'updateSipServer',
  'deleteSipServer',
  'listSipAccounts',
  'createSipAccount',
  'getSipAccount',
  'updateSipAccount',
  'deleteSipAccount',
  'createAssignment',
  'updateAssignment',
  'deleteAssignment',
  'listAuthMethods',
  'updateAuthMethod',
  'setAuthMethodOrder',
  'getPolicy',
  'putPolicy',
  'previewPolicy',
  'listDevices',
  'revokeDevice',
  'listAudit',
] as const satisfies readonly Operation[];

type Uncovered = Exclude<Operation, (typeof OPERATIONS)[number]>;
const everyOperationIsListed: [Uncovered] extends [never] ? true : false = true;

describe('admin API contract', () => {
  it('lists every operation of the interface', () => {
    expect(everyOperationIsListed).toBe(true);
  });

  it('is implemented by the mock and the HTTP client with the same operations', () => {
    const implementations: AdminApi[] = [new MockAdminApi(), new HttpAdminApi()];
    for (const implementation of implementations) {
      for (const operation of OPERATIONS) {
        expect(typeof implementation[operation]).toBe('function');
      }
    }
    expect(new MockAdminApi().signInMode).toBe('form');
    expect(new HttpAdminApi().signInMode).toBe('redirect');
  });

  it('fails the same way in both: an ApiError that wraps a problem with code and status', async () => {
    const mock = new MockAdminApi({ latencyMs: 0 });
    const notFound: typeof fetch = () =>
      Promise.resolve(
        new Response(
          JSON.stringify({ type: 'about:blank', status: 404, code: 'not_found', request_id: 'R' }),
          { status: 404, headers: { 'Content-Type': 'application/problem+json' } },
        ),
      );
    const http = new HttpAdminApi({ fetch: notFound });
    for (const implementation of [mock, http]) {
      const error = await implementation.getUser('nobody').catch((caught: unknown) => caught);
      expect(error).toBeInstanceOf(ApiError);
      expect((error as ApiError).problem).toMatchObject({
        status: 404,
        code: 'not_found',
        type: 'about:blank',
      });
    }
  });

  it('parses only well-formed problem members', () => {
    expect(
      parseProblem(
        {
          type: 't',
          status: 429,
          code: 'rate_limited',
          retry_after_seconds: 3,
          title: 7,
          request_id: 'x',
        },
        429,
      ),
    ).toEqual({
      type: 't',
      status: 429,
      code: 'rate_limited',
      retry_after_seconds: 3,
      request_id: 'x',
    });
    expect(parseProblem(null, 500)).toEqual({
      type: 'about:blank',
      status: 500,
      code: 'unparseable_error',
    });
    expect(parseProblem({ status: 'x', code: 1 }, 500).code).toBe('unparseable_error');
  });
});

const DOCUMENT = resolve(process.cwd(), '../docs/design/ADMIN-API.md');
const CONTRACT = resolve(process.cwd(), 'src/api/contract.ts');
const CLIENT = resolve(process.cwd(), 'src/api/http/HttpAdminApi.ts');

function normalise(path: string): string {
  return path.split('?')[0]?.replaceAll(/\{[a-zA-Z]+\}/g, '{id}') ?? '';
}

describe('ADMIN-API.md', () => {
  it('contains contract.ts one to one', () => {
    const contract = readFileSync(CONTRACT, 'utf8').trimEnd();
    const document = readFileSync(DOCUMENT, 'utf8');
    const begin = '<!-- contract:begin -->';
    const end = '<!-- contract:end -->';
    const block = document.slice(document.indexOf(begin) + begin.length, document.indexOf(end));
    expect(block.trim()).toBe(`\`\`\`ts\n${contract}\n\`\`\``);
  });

  it('documents every route the HTTP client calls', () => {
    const document = readFileSync(DOCUMENT, 'utf8');
    const source = readFileSync(CLIENT, 'utf8');
    const routes = [...source.matchAll(/this\.request\(\s*'([A-Z]+)',\s*[`']([^`']+)[`']/g)].map(
      (match) => ({
        method: match[1] ?? '',
        path: (match[2] ?? '')
          .replaceAll(/\$\{segment\([a-zA-Z]+\)\}/g, '{id}')
          .replace('${policyPath(target)}', '/policies/org'),
      }),
    );
    expect(routes.length).toBeGreaterThan(30);
    const documented = [...document.matchAll(/`([A-Z]+) ([^`]+)`/g)].flatMap((match) =>
      (match[2] ?? '').split(', ').map((path) => `${match[1] ?? ''} ${normalise(path)}`),
    );
    for (const route of routes) {
      expect(documented, `${route.method} ${route.path}`).toContain(
        `${route.method} ${normalise(route.path)}`,
      );
    }
  });
});
