import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type * as FormatModule from '../format';
import { renderRoute } from '../test/render';

vi.mock('../format', async (importOriginal) => {
  const actual = await importOriginal<typeof FormatModule>();
  return {
    ...actual,
    formatDateTimeSeconds: (): string => {
      throw new RangeError('Invalid time value');
    },
  };
});

describe('route error boundary', () => {
  it('keeps the console and offers a reload when a page fails to render', async () => {
    renderRoute('/audit');
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText('This page stopped working')).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Main navigation' })).toBeInTheDocument();
    expect(within(alert).getByRole('button', { name: 'Reload' })).toBeInTheDocument();
    expect(within(alert).getByText('Error unexpected_error · request —')).toBeInTheDocument();
  });
});
