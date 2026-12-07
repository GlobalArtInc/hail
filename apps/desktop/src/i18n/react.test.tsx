import { render } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { I18nProvider } from './react';

afterEach(() => {
  vi.restoreAllMocks();
  document.documentElement.lang = 'en';
});

describe('I18nProvider', () => {
  it('marks the document with the language resolved from the system', () => {
    vi.spyOn(navigator, 'languages', 'get').mockReturnValue(['ru-RU', 'en-US']);
    render(<I18nProvider preference="system">text</I18nProvider>);
    expect(document.documentElement).toHaveAttribute('lang', 'ru');
  });

  it('follows a changed preference', () => {
    const view = render(<I18nProvider preference="sr-Latn">text</I18nProvider>);
    expect(document.documentElement).toHaveAttribute('lang', 'sr-Latn');
    view.rerender(<I18nProvider preference="en">text</I18nProvider>);
    expect(document.documentElement).toHaveAttribute('lang', 'en');
  });
});
