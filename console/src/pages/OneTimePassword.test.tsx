import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderRoute } from '../test/render';

function stored(): string {
  const parts: string[] = [];
  for (const storage of [window.localStorage, window.sessionStorage]) {
    for (let index = 0; index < storage.length; index += 1) {
      const key = storage.key(index) ?? '';
      parts.push(key, storage.getItem(key) ?? '');
    }
  }
  return parts.join('\n');
}

describe('one-time password lifetime', () => {
  it('is gone when the administrator leaves the screen and is never written down', async () => {
    const { user, router } = renderRoute('/users/usr_ana');
    await user.click(await screen.findByRole('button', { name: 'Reset password' }));
    const form = await screen.findByRole('dialog', { name: 'Reset password for Ana Ribeiro' });
    await user.click(within(form).getByRole('button', { name: 'Reset password' }));
    const reveal = await screen.findByRole('dialog', { name: 'New one-time password' });
    const password = within(reveal).getByLabelText<HTMLInputElement>('One-time password').value;
    expect(password).toMatch(/^[a-z2-9]{4}(-[a-z2-9]{4}){6}$/);
    expect(stored()).not.toContain(password);
    expect(JSON.stringify(router.state.location)).not.toContain(password);
    expect(window.location.href).not.toContain(password);

    await router.navigate('/groups');
    await screen.findByRole('heading', { name: 'Groups', level: 1 });
    expect(screen.queryByRole('dialog', { name: 'New one-time password' })).not.toBeInTheDocument();
    expect(document.body.innerHTML).not.toContain(password);
    expect(stored()).not.toContain(password);

    await router.navigate(-1);
    await screen.findByRole('heading', { name: 'Ana Ribeiro', level: 1 });
    expect(screen.queryByLabelText('One-time password')).not.toBeInTheDocument();
    expect(document.body.innerHTML).not.toContain(password);
    expect(JSON.stringify(router.state.location)).not.toContain(password);
  });
});
