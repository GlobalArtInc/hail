import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import { FakeBackend, signInSnapshot } from '../../test/fakeBackend';

const SERVER = {
  name: '',
  email: '',
  server: 'hail.corp.example',
  organisation: 'Corp',
  id: null,
  avatar: null,
};

describe('sign-in route on the real core', () => {
  it('shows provisioning after sign-in on the default route and then the main window', () => {
    const backend = new FakeBackend(signInSnapshot({ step: 'address' }));
    window.location.hash = '';
    render(<App backend={backend} showDevTools={false} />);
    backend.show(
      signInSnapshot(
        { step: 'provisioning', domain: 'hail.corp.example', provisioningDone: 1 },
        { session: 'signed-in', user: SERVER },
      ),
    );
    expect(screen.getByRole('heading', { name: 'Setting up your lines' })).toBeInTheDocument();
    expect(screen.queryByText('No accounts to call from')).toBeNull();
    backend.show(signInSnapshot({ step: 'address' }, { session: 'signed-in', user: SERVER }));
    expect(screen.queryByText('Setting up your lines')).toBeNull();
    expect(screen.getByText('No accounts to call from')).toBeInTheDocument();
  });
});
