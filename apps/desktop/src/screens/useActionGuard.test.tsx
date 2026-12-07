import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BackendProvider } from '../backend/react';
import { FakeBackend } from '../test/fakeBackend';
import { baseSnapshot } from '../backend/mock/fixtures';
import { GUARD_RELEASE_MS, useActionGuard } from './useActionGuard';

interface ProbeProps {
  readonly signature: string;
  readonly send: () => void;
}

function Probe({ signature, send }: ProbeProps) {
  const guard = useActionGuard(signature);
  return (
    <button
      type="button"
      disabled={guard.busy}
      onClick={() => {
        guard.run(send);
      }}
    >
      go
    </button>
  );
}

function setup(send: () => void, signature = 'a') {
  const backend = new FakeBackend(baseSnapshot());
  const view = render(
    <BackendProvider backend={backend}>
      <Probe signature={signature} send={send} />
    </BackendProvider>,
  );
  return { backend, view };
}

describe('action guard', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('runs the action once and keeps the button off until the time is up', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const send = vi.fn();
    setup(send);
    await user.dblClick(screen.getByRole('button', { name: 'go' }));
    expect(send).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: 'go' })).toBeDisabled();
    act(() => {
      vi.advanceTimersByTime(GUARD_RELEASE_MS + 10);
    });
    expect(screen.getByRole('button', { name: 'go' })).toBeEnabled();
  });

  it('lets go when the state it watches changes', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const send = vi.fn();
    const { view } = setup(send, 'a');
    await user.click(screen.getByRole('button', { name: 'go' }));
    expect(screen.getByRole('button', { name: 'go' })).toBeDisabled();
    view.rerender(
      <BackendProvider backend={new FakeBackend(baseSnapshot())}>
        <Probe signature="b" send={send} />
      </BackendProvider>,
    );
    expect(screen.getByRole('button', { name: 'go' })).toBeEnabled();
  });

  it('lets go when an error arrives', async () => {
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const { backend } = setup(vi.fn());
    await user.click(screen.getByRole('button', { name: 'go' }));
    backend.show({ error: { code: 'command-failed', detail: 'refused' } });
    expect(screen.getByRole('button', { name: 'go' })).toBeEnabled();
  });
});
