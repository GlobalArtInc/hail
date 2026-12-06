import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { problem } from '../api/errors';
import { createApi, expectNoViolations, renderRoute } from '../test/render';

describe('overview', () => {
  it('shows the tiles, the attention list and the server card', async () => {
    const { container } = renderRoute('/');
    expect(await screen.findByRole('heading', { name: 'Needs attention' })).toBeInTheDocument();
    expect(screen.getByText('Lena Novak is locked out')).toBeInTheDocument();
    expect(
      screen.getByText('Nobody receives Lisbon reception and Fax gateway test.'),
    ).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: /^Users/ }).length).toBeGreaterThan(0);
    await expectNoViolations(container);
  });

  it('shows the setup checklist on a fresh install', async () => {
    renderRoute('/', { scenario: 'empty' });
    expect(
      await screen.findByRole('heading', { name: 'Set up Hail in six steps' }),
    ).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'Start' })).toHaveLength(4);
  });

  it('shows a loading status that never resolves in the loading scenario', async () => {
    renderRoute('/', { scenario: 'loading' });
    expect(await screen.findByText('Loading overview')).toBeInTheDocument();
  });

  it('shows a retryable error with the code and request id', async () => {
    const { state, user } = renderRoute('/', { scenario: 'error' });
    expect(
      await screen.findByText(/Error service_unavailable · request 01JDZ4M2Q8/),
    ).toBeInTheDocument();
    state.scenario = 'default';
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { name: 'Needs attention' })).toBeInTheDocument();
  });

  it('says the overview is not available yet when the server does not route it', async () => {
    const prepared = createApi();
    prepared.api.getOverview = () => Promise.reject(problem(404, 'not_found'));
    const { user } = renderRoute('/', { prepared });
    expect(
      await screen.findByRole('heading', {
        name: "The overview isn't available on this server yet",
      }),
    ).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Try again' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: 'Go to users' }));
    expect(await screen.findByRole('heading', { name: 'Users', level: 1 })).toBeInTheDocument();
  });

  it('shows the dev-mode banner only when the server reports dev_mode', async () => {
    const first = renderRoute('/', { devMode: true });
    expect(
      await screen.findByText(/Development mode\. This server is for local testing only/),
    ).toBeInTheDocument();
    first.unmount();
    renderRoute('/', { devMode: false });
    await screen.findByRole('heading', { name: 'Needs attention' });
    expect(screen.queryByText(/Development mode\./)).not.toBeInTheDocument();
  });
});
