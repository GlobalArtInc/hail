import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import type { ChallengeField, SignInState } from '../../backend/types';
import { FakeBackend, signInSnapshot } from '../../test/fakeBackend';

const SECRET = 'pw-sentinel-5521';
const CODE = '913377';

const TEAMS = [
  { value: 'sales', label: 'Sales' },
  { value: 'support', label: 'Support' },
];

function offices(count: number) {
  return ['a', 'b', 'c', 'd', 'e'].slice(0, count).map((value) => ({
    value,
    label: `Office ${value}`,
  }));
}

const FIELDS: readonly ChallengeField[] = [
  { name: 'username', label: 'Username', kind: 'text', required: true, options: null },
  { name: 'password', label: 'Password', kind: 'secret', required: true, options: null },
  { name: 'code', label: 'One-time code', kind: 'code', required: false, options: null },
  { name: 'team', label: 'Team', kind: 'choice', required: true, options: TEAMS },
];

function state(patch: Partial<SignInState>, fields: readonly ChallengeField[] = FIELDS) {
  return {
    step: 'challenge',
    address: 'ana@corp.example',
    domain: 'hail.corp.example',
    organisation: 'Corp',
    challenge: { stepId: 'credentials', intro: 'Welcome back', fields },
    ...patch,
  } satisfies Partial<SignInState>;
}

function renderForm(patch: Partial<SignInState> = {}, fields: readonly ChallengeField[] = FIELDS) {
  const backend = new FakeBackend(signInSnapshot(state(patch, fields)));
  window.location.hash = '#/signin';
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

describe('generic challenge form', () => {
  it('draws a choice as radios, keeps its value and sends it with the others', async () => {
    const user = userEvent.setup();
    const backend = renderForm();
    const group = screen.getByRole('radiogroup', { name: 'Team' });
    expect(group).toHaveAttribute('aria-required', 'true');
    expect(screen.getByRole('radio', { name: 'Sales' })).not.toBeChecked();
    const submit = screen.getByRole('button', { name: 'Sign in' });
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'ana' } });
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: SECRET } });
    expect(submit).toBeDisabled();
    await user.click(screen.getByRole('radio', { name: 'Support' }));
    expect(submit).toBeEnabled();
    await user.click(submit);
    expect(backend.call('submitChallenge')).toHaveBeenCalledExactlyOnceWith({
      username: 'ana',
      password: SECRET,
      team: 'support',
    });
    expect(screen.getByRole('radio', { name: 'Support' })).toBeChecked();
  });

  it.each([
    [4, 'radiogroup'],
    [5, 'combobox'],
  ] as const)('draws a required choice of %i options as a required %s', (count, role) => {
    renderForm({}, [
      { name: 'office', label: 'Office', kind: 'choice', required: true, options: offices(count) },
    ]);
    expect(screen.getByRole(role, { name: 'Office' })).toHaveAttribute('aria-required', 'true');
  });

  it('sends the option chosen in a long choice', () => {
    const backend = renderForm({}, [
      { name: 'office', label: 'Office', kind: 'choice', required: true, options: offices(5) },
    ]);
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeDisabled();
    fireEvent.change(screen.getByRole('combobox', { name: 'Office' }), { target: { value: 'c' } });
    fireEvent.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(backend.call('submitChallenge')).toHaveBeenCalledExactlyOnceWith({ office: 'c' });
  });

  it('sends only what was typed and marks optional fields', async () => {
    const user = userEvent.setup();
    const backend = renderForm({}, [
      { name: 'user', label: 'User', kind: 'text', required: true, options: null },
      { name: 'note', label: 'Note', kind: 'text', required: false, options: null },
    ]);
    expect(screen.getByLabelText('User')).toHaveAttribute('aria-required', 'true');
    expect(screen.getByText('Optional')).toBeInTheDocument();
    await user.type(screen.getByLabelText('User'), 'ana');
    await user.type(screen.getByLabelText(/Note/), 'x');
    await user.clear(screen.getByLabelText(/Note/));
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(backend.call('submitChallenge')).toHaveBeenCalledExactlyOnceWith({ user: 'ana' });
  });

  it('leaves no password or code in the fields or the page after sending', async () => {
    const user = userEvent.setup();
    const backend = renderForm();
    await user.type(screen.getByLabelText('Username'), 'ana');
    await user.type(screen.getByLabelText('Password'), SECRET);
    await user.type(screen.getByLabelText(/One-time code/), CODE);
    await user.click(screen.getByRole('radio', { name: 'Sales' }));
    await user.click(screen.getByRole('button', { name: 'Show' }));
    expect(screen.getByLabelText('Password')).toHaveAttribute('type', 'text');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(backend.call('submitChallenge')).toHaveBeenCalledOnce();
    expect(screen.getByLabelText('Password')).toHaveValue('');
    expect(screen.getByLabelText(/One-time code/)).toHaveValue('');
    expect(screen.getByLabelText('Username')).toHaveValue('ana');
    expect(document.body.innerHTML).not.toContain(SECRET);
    expect(document.body.innerHTML).not.toContain(CODE);
    expect(window.location.href).not.toContain(SECRET);
  });

  it('keeps the typed user name when the server shows the step again with an error', async () => {
    const user = userEvent.setup();
    const backend = renderForm();
    await user.type(screen.getByLabelText('Username'), 'ana');
    backend.show(
      signInSnapshot(
        state({ step: 'challenge-error', serverMessage: 'Wrong username or password.' }),
      ),
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Wrong username or password.');
    expect(screen.getByLabelText('Username')).toHaveValue('ana');
    expect(screen.getByLabelText('Password')).toHaveAttribute('aria-invalid', 'true');
  });

  it('starts empty when the next step has other fields', async () => {
    const user = userEvent.setup();
    const backend = renderForm();
    await user.type(screen.getByLabelText('Username'), 'ana');
    backend.show(
      signInSnapshot(
        state({}, [{ name: 'pin', label: 'PIN', kind: 'code', required: true, options: null }]),
      ),
    );
    expect(screen.queryByLabelText('Username')).toBeNull();
    expect(screen.getByLabelText('PIN')).toHaveValue('');
    expect(screen.getByText('Welcome back')).toBeInTheDocument();
  });

  it('starts empty when a new step asks for the same fields', () => {
    const backend = renderForm();
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'ana' } });
    fireEvent.click(screen.getByRole('radio', { name: 'Sales' }));
    backend.show(
      signInSnapshot(state({ challenge: { stepId: 'confirm', intro: null, fields: FIELDS } })),
    );
    expect(screen.getByLabelText('Username')).toHaveValue('');
    expect(screen.getByRole('radio', { name: 'Sales' })).not.toBeChecked();
  });

  it('keeps no choice that the new options of the same step lack', () => {
    const backend = renderForm();
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'ana' } });
    fireEvent.change(screen.getByLabelText('Password'), { target: { value: SECRET } });
    fireEvent.click(screen.getByRole('radio', { name: 'Sales' }));
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeEnabled();
    const other = FIELDS.map((field) =>
      field.kind === 'choice' ? { ...field, options: [{ value: 'ops', label: 'Ops' }] } : field,
    );
    backend.show(signInSnapshot(state({}, other)));
    expect(screen.getByRole('radio', { name: 'Ops' })).not.toBeChecked();
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeDisabled();
  });

  it('puts the keyboard back in the password field after a wrong password', async () => {
    const user = userEvent.setup();
    const backend = renderForm({}, FIELDS.slice(0, 2));
    fireEvent.change(screen.getByLabelText('Username'), { target: { value: 'ana' } });
    await user.type(screen.getByLabelText('Password'), 'x{Enter}');
    expect(backend.call('submitChallenge')).toHaveBeenCalledOnce();
    backend.show(signInSnapshot(state({ busy: true }, FIELDS.slice(0, 2))));
    if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
    backend.show(
      signInSnapshot(
        state({ step: 'challenge-error', serverMessage: 'Wrong.' }, FIELDS.slice(0, 2)),
      ),
    );
    expect(screen.getByLabelText('Password')).toHaveFocus();
  });

  it('offers back to the methods and restart, and sends each once', async () => {
    const user = userEvent.setup();
    const backend = renderForm();
    await user.click(screen.getByRole('button', { name: 'Other sign-in methods' }));
    await user.click(screen.getByRole('button', { name: 'Use a different server' }));
    expect(backend.call('signInBack')).toHaveBeenCalledOnce();
    expect(backend.call('signInRestart')).toHaveBeenCalledOnce();
  });

  it('turns every control off while a step runs and sends nothing', async () => {
    const user = userEvent.setup();
    const backend = renderForm({ busy: true });
    expect(screen.getByLabelText('Username')).toBeDisabled();
    expect(screen.getByLabelText('Password')).toBeDisabled();
    expect(screen.getByRole('radio', { name: 'Sales' })).toBeDisabled();
    const submit = screen.getByRole('button', { name: 'Sign in' });
    expect(submit).toBeDisabled();
    expect(submit).toHaveAttribute('aria-busy', 'true');
    await user.click(submit);
    fireEvent.submit(screen.getByLabelText('Username').closest('form')!);
    expect(backend.call('submitChallenge')).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Use a different server' })).toBeEnabled();
  });

  it('does not send a filled form when the core turns busy before the submit arrives', async () => {
    const user = userEvent.setup();
    const only: readonly ChallengeField[] = [
      { name: 'user', label: 'User', kind: 'text', required: true, options: null },
    ];
    const backend = renderForm({}, only);
    await user.type(screen.getByLabelText('User'), 'ana');
    backend.show(signInSnapshot(state({ busy: true }, only)));
    fireEvent.submit(screen.getByLabelText('User').closest('form')!);
    expect(backend.call('submitChallenge')).not.toHaveBeenCalled();
  });

  it('shows a network failure on the step and keeps the form usable', () => {
    renderForm({ failure: 'offline' });
    expect(screen.getByRole('alert')).toHaveTextContent('No network connection');
    expect(screen.getByLabelText('Username')).toBeEnabled();
  });
});
