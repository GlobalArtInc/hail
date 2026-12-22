import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { App } from '../App';
import { SALES_LINE } from '../backend/mock/fixtures';
import type { RegistrationFailure } from '../backend/types';
import { stubBackend } from '../test/stubBackend';

function show(registrationFailure: RegistrationFailure | null) {
  window.location.hash = '#/keypad';
  const backend = stubBackend({
    accounts: [{ ...SALES_LINE, status: 'failed', registrationFailure }],
  });
  render(<App backend={backend} showDevTools={false} />);
}

describe('registration failure banner', () => {
  it('names the account and explains a refusal that may be the device limit', () => {
    show({ reason: 'forbidden', status: 403, text: '403 Forbidden' });
    expect(screen.getByText("Can't register Sales line")).toBeInTheDocument();
    expect(
      screen.getByText(/ask your administrator to allow several registrations/),
    ).toBeInTheDocument();
    expect(screen.getByText('Server reply: 403 Forbidden')).toBeInTheDocument();
  });

  it('says nothing about a code when the core reported no reason', () => {
    show(null);
    expect(screen.getByText("Can't register Sales line")).toBeInTheDocument();
    expect(screen.getByText("The PBX didn't register this line.")).toBeInTheDocument();
    expect(document.body.textContent).not.toContain('403');
    expect(screen.queryByText(/Server reply/)).not.toBeInTheDocument();
  });
});
