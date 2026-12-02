import { render } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MockBackend } from './mock/MockBackend';
import { BackendProvider } from './react';

describe('BackendProvider', () => {
  it('starts the backend on mount and stops it on unmount', () => {
    const backend = new MockBackend('ready');
    const start = vi.spyOn(backend, 'start');
    const stop = vi.spyOn(backend, 'stop');
    const { unmount } = render(
      <BackendProvider backend={backend}>
        <span />
      </BackendProvider>,
    );
    expect(start).toHaveBeenCalledOnce();
    expect(stop).not.toHaveBeenCalled();
    unmount();
    expect(stop).toHaveBeenCalledOnce();
  });
});
