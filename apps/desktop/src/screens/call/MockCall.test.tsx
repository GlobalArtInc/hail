import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from '../../App';
import { MockBackend } from '../../backend/mock/MockBackend';
import { SCENARIOS } from '../../backend/mock/scenarios';

function renderMock(scenario: string, hash: string): MockBackend {
  window.location.hash = hash;
  const backend = new MockBackend(scenario);
  render(<App backend={backend} showDevTools={false} />);
  return backend;
}

const RAW_KEY = /\b(app|error|common)\.[a-z][a-z0-9_]*(\.[a-z0-9_]+)+\b/;

describe('call screens on the mock backend', () => {
  it('accepts a transfer request by dialling its target', async () => {
    const user = userEvent.setup();
    const backend = renderMock('call-transfer-request', '#/call');
    await user.click(screen.getByRole('button', { name: 'Accept' }));
    expect(backend.getSnapshot().calls).toHaveLength(2);
    expect(screen.queryByRole('group', { name: 'Transfer request' })).not.toBeInTheDocument();
  });

  it('turns Do Not Disturb on and shows the indicator', async () => {
    const user = userEvent.setup();
    const backend = renderMock('call', '#/call');
    await user.click(screen.getByRole('button', { name: 'Do Not Disturb' }));
    expect(backend.getSnapshot().settings.doNotDisturb).toBe(true);
    expect(screen.getByText('Do Not Disturb is on')).toBeInTheDocument();
  });

  it('refuses a number the engine could not dial with a message under the field', async () => {
    const user = userEvent.setup();
    const backend = renderMock('ready', '#/keypad');
    await user.type(screen.getByRole('combobox', { name: 'Number or name' }), '12#');
    await user.click(screen.getByRole('button', { name: 'Call' }));
    expect(backend.getSnapshot().calls).toHaveLength(0);
    expect(screen.getByRole('alert')).toHaveTextContent("Hail can't dial that");
    expect(document.querySelector('.banner-title')).toBeNull();
  });

  it('calls from a personal account when the user works without a server', async () => {
    const user = userEvent.setup();
    const backend = renderMock('personal-only', '#/keypad');
    expect(screen.getByLabelText('Call from')).toHaveDisplayValue(/Personal/);
    await user.type(screen.getByRole('combobox', { name: 'Number or name' }), '5551234');
    await user.click(screen.getByRole('button', { name: 'Call' }));
    expect(backend.getSnapshot().calls[0]?.accountId).toBe('acc-personal');
  });

  it.each(SCENARIOS.filter((scenario) => scenario.group === 'call').map((scenario) => scenario.id))(
    'shows no raw translation key in the %s scenario',
    (scenario) => {
      renderMock(scenario, '#/call');
      expect(document.body.textContent).not.toMatch(RAW_KEY);
    },
  );

  it.each(['incoming', 'incoming-waiting', 'incoming-stacked'])(
    'shows no raw translation key in the %s window',
    (scenario) => {
      renderMock(scenario, '#/incoming');
      expect(document.body.textContent).not.toMatch(RAW_KEY);
    },
  );
});
