import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { Session } from '../api/contract';
import { HttpAdminApi } from '../api/http/HttpAdminApi';
import { expectNoViolations, renderApp, renderRoute } from '../test/render';

const SESSION: Session = {
  admin: { id: 'u1', email: 'a@example.com', display_name: 'A', roles: ['admin'] },
  csrf_token: 'csrf-1',
  dev_mode: false,
  organisation_name: 'Example Corp',
  server: { version: '1.0.0', address: 'hail.example.com' },
};

function reply(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function redirectApi(signInUrl: string, sessionAppears: boolean) {
  let sessionReads = 0;
  const navigate = vi.fn();
  const fetcher = (input: RequestInfo | URL): Promise<Response> => {
    const url = input instanceof Request ? input.url : input.toString();
    if (url.endsWith('/.well-known/hail')) {
      return Promise.resolve(
        reply(200, { issuer: 'https://hail.example.com', name: 'Example Corp' }),
      );
    }
    if (url.endsWith('/session')) {
      sessionReads += 1;
      return Promise.resolve(
        sessionAppears && sessionReads > 1
          ? reply(200, SESSION)
          : reply(401, {
              type: 'about:blank',
              status: 401,
              code: 'unauthenticated',
              sign_in_url: signInUrl,
            }),
      );
    }
    return Promise.resolve(
      reply(503, { type: 'about:blank', status: 503, code: 'service_unavailable' }),
    );
  };
  return { api: new HttpAdminApi({ fetch: fetcher, navigate }), navigate };
}

describe('sign in through the server page', () => {
  it('opens the console when a session already exists instead of waiting forever', async () => {
    const { api, navigate } = redirectApi('/oauth/authorize?client_id=hail-console', true);
    const { user, router } = renderApp('/login', api);
    await user.click(await screen.findByRole('button', { name: 'Continue to sign in' }));
    expect(await screen.findByRole('navigation', { name: 'Main navigation' })).toBeInTheDocument();
    expect(router.state.location.pathname).toBe('/');
    expect(navigate).not.toHaveBeenCalled();
  });

  it('stays on the page with an explanation when the sign-in address is unsafe', async () => {
    const { api, navigate } = redirectApi('/.//evil.example/x', false);
    const { user } = renderApp('/login', api);
    await user.click(await screen.findByRole('button', { name: 'Continue to sign in' }));
    expect(await screen.findByText('Sign-in address refused')).toBeInTheDocument();
    expect(navigate).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Continue to sign in' })).toBeEnabled();
  });
});

describe('sign in', () => {
  it('sends an expired session back to the sign-in page with an explanation', async () => {
    const { api, user } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await api.signOut();
    await user.type(screen.getByRole('searchbox', { name: 'Search by name or e-mail' }), 'a');
    expect(
      await screen.findByRole('heading', { name: 'Sign in to Example Corp' }),
    ).toBeInTheDocument();
    expect(
      screen.getByText('Your session has ended. Sign in again to continue.'),
    ).toBeInTheDocument();
  });

  it('redirects a signed-out visitor from any screen to the sign-in page', async () => {
    renderRoute('/users', { signedIn: false });
    expect(
      await screen.findByRole('heading', { name: 'Sign in to Example Corp' }),
    ).toBeInTheDocument();
    expect(screen.getByText('hail.example.com')).toBeInTheDocument();
    expect(screen.getByText('Hail server 1.0.0')).toBeInTheDocument();
  });

  it('is accessible and the password field is a plain password input', async () => {
    const { container } = renderRoute('/login', { signedIn: false });
    const password = await screen.findByLabelText('Password');
    expect(password).toHaveAttribute('type', 'password');
    expect(password).toHaveAttribute('autocomplete', 'current-password');
    await expectNoViolations(container);
  });

  it('shows a wrong-password error and then signs in', async () => {
    const { user } = renderRoute('/login', { signedIn: false });
    await user.type(await screen.findByLabelText('Username or e-mail'), 'rui.costa@example.com');
    await user.type(screen.getByLabelText('Password'), 'wrong');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(await screen.findByText('Wrong username or password.')).toBeInTheDocument();
    expect(screen.getByRole('alert')).toBeInTheDocument();
    await user.clear(screen.getByLabelText('Password'));
    await user.type(screen.getByLabelText('Password'), 'a-good-password');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(await screen.findByRole('heading', { name: 'Overview', level: 1 })).toBeInTheDocument();
  });

  it('tells a locked-out account how long to wait', async () => {
    const { user } = renderRoute('/login', { signedIn: false });
    await user.type(await screen.findByLabelText('Username or e-mail'), 'locked@example.com');
    await user.type(screen.getByLabelText('Password'), 'whatever');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(await screen.findByText('Too many attempts')).toBeInTheDocument();
    expect(
      screen.getByText(
        'Sign-in is paused for this account. Try again in 15 minutes or ask your administrator.',
      ),
    ).toBeInTheDocument();
  });

  it('reports a busy server', async () => {
    const { user } = renderRoute('/login', { signedIn: false });
    await user.type(await screen.findByLabelText('Username or e-mail'), 'unavailable@example.com');
    await user.type(screen.getByLabelText('Password'), 'whatever');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(await screen.findByText('The server is busy')).toBeInTheDocument();
  });

  it('forces a password change with live rules', async () => {
    const { user } = renderRoute('/login', { signedIn: false });
    await user.type(await screen.findByLabelText('Username or e-mail'), 'change@example.com');
    await user.type(screen.getByLabelText('Password'), 'temporary-pass-1');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(
      await screen.findByRole('heading', { name: 'Choose a new password' }),
    ).toBeInTheDocument();
    const next = screen.getByLabelText('New password');
    const submit = screen.getByRole('button', { name: 'Save and continue' });
    expect(submit).toBeDisabled();
    await user.type(next, 'a-much-better-password');
    expect(submit).toBeEnabled();
    await user.type(screen.getByLabelText('Repeat new password'), 'different');
    await user.click(submit);
    expect(await screen.findByText('The two passwords differ.')).toBeInTheDocument();
    await user.clear(screen.getByLabelText('Repeat new password'));
    await user.type(screen.getByLabelText('Repeat new password'), 'a-much-better-password');
    await user.click(submit);
    expect(await screen.findByRole('heading', { name: 'Overview', level: 1 })).toBeInTheDocument();
  });

  it('shows the dev-mode banner on the sign-in page too', async () => {
    renderRoute('/login', { signedIn: false, devMode: true });
    expect(
      await screen.findByText(/Development mode\. This server is for local testing only/),
    ).toBeInTheDocument();
  });
});
