import { render } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../App';
import { FakeBackend, signInSnapshot } from '../test/fakeBackend';

const SERVER = { name: '', email: '', server: 'hail.corp.example', organisation: 'Corp' };

describe('sidebar user', () => {
  it('names only the server in the sidebar when the user name is unknown', () => {
    const backend = new FakeBackend(
      signInSnapshot({ step: 'address' }, { session: 'signed-in', user: SERVER }),
    );
    window.location.hash = '#/keypad';
    const { container } = render(<App backend={backend} showDevTools={false} />);
    const side = container.querySelector('.side-user');
    expect(side).toHaveTextContent('hail.corp.example');
    expect(side?.querySelector('strong')).toBeNull();
    expect(side?.querySelector('.avatar')).toBeNull();
  });
});
