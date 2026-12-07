import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { App } from '../../App';
import { MockBackend } from '../../backend/mock/MockBackend';

const SECRET = 'pw-sentinel-3302';

describe('challenge form', () => {
  it('clears the password as soon as the answer is sent and keeps the user name', async () => {
    const user = userEvent.setup();
    const backend = new MockBackend('first-run');
    backend.dev.jumpToSignInStep('challenge');
    const sent = vi.fn<(values: Readonly<Record<string, string>>) => void>();
    backend.actions.submitChallenge = sent;
    window.location.hash = '#/signin';
    render(<App backend={backend} showDevTools={false} />);
    await user.type(screen.getByLabelText('Username'), 'ana');
    await user.type(screen.getByLabelText('Password'), SECRET);
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(sent).toHaveBeenCalledWith({ username: 'ana', password: SECRET });
    expect(screen.getByLabelText('Password')).toHaveValue('');
    expect(screen.getByLabelText('Username')).toHaveValue('ana');
    expect(window.location.href).not.toContain(SECRET);
  });
});
