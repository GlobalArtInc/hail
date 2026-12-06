import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderRoute } from '../test/render';

type Rendered = ReturnType<typeof renderRoute>;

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

async function revealed(): Promise<string> {
  const reveal = await screen.findByRole('dialog', { name: 'New one-time password' });
  const password = within(reveal).getByLabelText<HTMLInputElement>('One-time password').value;
  expect(password).toMatch(/^[a-z2-9]{4}(-[a-z2-9]{4}){6}$/);
  return password;
}

async function expectGoneAfterLeaving(router: Rendered['router'], password: string): Promise<void> {
  expect(stored()).not.toContain(password);
  expect(JSON.stringify(router.state.location)).not.toContain(password);
  expect(window.location.href).not.toContain(password);
  expect(JSON.stringify(window.history.state)).not.toContain(password);
  await router.navigate('/groups');
  await screen.findByRole('heading', { name: 'Groups', level: 1 });
  expect(document.body.innerHTML).not.toContain(password);
  expect(stored()).not.toContain(password);
  await router.navigate(-1);
  await screen.findByRole('heading', { name: 'Users', level: 1 });
  expect(screen.queryByLabelText('One-time password')).not.toBeInTheDocument();
  expect(document.body.innerHTML).not.toContain(password);
  expect(JSON.stringify(router.state.location)).not.toContain(password);
  expect(JSON.stringify(window.history.state)).not.toContain(password);
}

describe('one-time password lifetime', () => {
  it('leaves no trace of the password issued with a new user', async () => {
    const { user, router } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getAllByRole('button', { name: 'Add user' })[0] as HTMLElement);
    const dialog = await screen.findByRole('dialog', { name: 'Add user' });
    await user.type(within(dialog).getByLabelText('Display name'), 'Hana Test');
    await user.type(within(dialog).getByLabelText('E-mail'), 'hana.test@example.com');
    await user.click(within(dialog).getByRole('button', { name: 'Add user' }));
    await expectGoneAfterLeaving(router, await revealed());
  });

  it('leaves no trace of a password reset from the list', async () => {
    const { user, router } = renderRoute('/users');
    await screen.findByRole('table', { name: 'Users' });
    await user.click(screen.getByRole('button', { name: 'Actions for Ana Ribeiro' }));
    await user.click(screen.getByRole('menuitem', { name: 'Reset password' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset password for Ana Ribeiro' });
    await user.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    await expectGoneAfterLeaving(router, await revealed());
  });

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
