import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { I18nProvider } from '../i18n/react';
import {
  Avatar,
  Banner,
  Button,
  Checkbox,
  Counter,
  IconButton,
  LevelMeter,
  SecretField,
  Sheet,
  Switch,
  Tooltip,
} from './index';

interface HostProps {
  readonly open: boolean;
}

function wrap(node: React.ReactNode) {
  return render(<I18nProvider preference="en">{node}</I18nProvider>);
}

describe('buttons', () => {
  it('names an icon button from its label and keeps it focusable', async () => {
    const onClick = vi.fn();
    wrap(<IconButton icon="settings" label="Settings" onClick={onClick} />);
    const button = screen.getByRole('button', { name: 'Settings' });
    expect(button).toHaveAttribute('title', 'Settings');
    expect(button).not.toHaveAttribute('aria-label');
    await userEvent.tab();
    expect(button).toHaveFocus();
    await userEvent.keyboard('{Enter}');
    expect(onClick).toHaveBeenCalledOnce();
  });

  it('disables and marks a busy button', () => {
    wrap(
      <Button busy variant="primary">
        Continue
      </Button>,
    );
    const button = screen.getByRole('button', { name: 'Continue' });
    expect(button).toBeDisabled();
    expect(button).toHaveAttribute('aria-busy', 'true');
  });
});

describe('form controls', () => {
  it('exposes a switch with its state and toggles from the keyboard', async () => {
    const onChange = vi.fn();
    wrap(<Switch label="Ring" checked={false} onChange={onChange} />);
    const control = screen.getByRole('switch', { name: 'Ring' });
    await userEvent.tab();
    await userEvent.keyboard(' ');
    expect(control).not.toBeChecked();
    expect(onChange).toHaveBeenCalledWith(true);
  });

  it('labels a checkbox by its text', () => {
    wrap(
      <Checkbox checked onChange={vi.fn()}>
        Reduce background noise
      </Checkbox>,
    );
    expect(screen.getByRole('checkbox', { name: 'Reduce background noise' })).toBeChecked();
  });

  it('toggles secret visibility with a pressed button', async () => {
    wrap(<SecretField label="Password" defaultValue="hunter2" />);
    const input = screen.getByLabelText('Password');
    expect(input).toHaveAttribute('type', 'password');
    const toggle = screen.getByRole('button', { name: 'Show' });
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    await userEvent.click(toggle);
    expect(input).toHaveAttribute('type', 'text');
    expect(screen.getByRole('button', { name: 'Show' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('exposes a level meter with its value clamped', () => {
    wrap(<LevelMeter label="Input level" percent={140} />);
    const meter = screen.getByRole('meter', { name: 'Input level' });
    expect(meter).toHaveAttribute('aria-valuenow', '100');
  });
});

describe('banner and sheet', () => {
  it('announces blocking banners as alerts', () => {
    wrap(
      <Banner tone="danger" icon="circle-alert" role="alert" title="Problem">
        Details
      </Banner>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Problem');
  });

  it('labels a dialog, focuses the safe button, closes on Escape and returns focus', async () => {
    const onClose = vi.fn();
    function Host({ open }: HostProps) {
      return (
        <I18nProvider preference="en">
          <button type="button">Trigger</button>
          {open ? (
            <Sheet
              role="alertdialog"
              title="Sign out?"
              onClose={onClose}
              footer={
                <>
                  <Button data-autofocus>Cancel</Button>
                  <Button variant="danger">Sign out</Button>
                </>
              }
            />
          ) : null}
        </I18nProvider>
      );
    }
    const { rerender } = render(<Host open={false} />);
    screen.getByRole('button', { name: 'Trigger' }).focus();
    rerender(<Host open />);
    expect(screen.getByRole('alertdialog', { name: 'Sign out?' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await userEvent.tab();
    await userEvent.tab();
    expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await userEvent.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledOnce();
    rerender(<Host open={false} />);
    expect(screen.getByRole('button', { name: 'Trigger' })).toHaveFocus();
  });
});

describe('tooltip', () => {
  it('keeps the reason reachable from the keyboard when its button is disabled', async () => {
    wrap(
      <Tooltip text="Managed accounts can't be removed" label="Remove account" disabled>
        {(describedBy) => (
          <IconButton icon="minus" label="Remove account" disabled aria-describedby={describedBy} />
        )}
      </Tooltip>,
    );
    await userEvent.tab();
    const host = screen.getByRole('button', { name: 'Remove account' });
    expect(host).toHaveFocus();
    expect(host).toHaveAttribute('aria-disabled', 'true');
    const described = document.getElementById(host.getAttribute('aria-describedby') ?? '');
    expect(described).toHaveTextContent("Managed accounts can't be removed");
  });
});

describe('counter and inert background', () => {
  it('adds the count label to the name of the control it sits in', () => {
    wrap(
      <a href="#/recents">
        <span>Recents</span>
        <Counter count={3} label="3 new" />
      </a>,
    );
    expect(screen.getByRole('link', { name: /^Recents\s*3 new$/ })).toBeInTheDocument();
  });

  it('makes everything behind a sheet inert and restores it on close', () => {
    function Host({ open }: HostProps) {
      return (
        <I18nProvider preference="en">
          <main>
            <button type="button">Trigger</button>
          </main>
          <aside>
            <button type="button">Side</button>
          </aside>
          {open ? <Sheet title="Sheet" footer={<Button>Close</Button>} /> : null}
        </I18nProvider>
      );
    }
    const { rerender } = render(<Host open={false} />);
    rerender(<Host open />);
    expect(document.querySelector('main')).toHaveAttribute('inert');
    expect(document.querySelector('aside')).toHaveAttribute('inert');
    expect(screen.getByRole('dialog')).not.toHaveAttribute('inert');
    rerender(<Host open={false} />);
    expect(document.querySelector('main')).not.toHaveAttribute('inert');
    expect(document.querySelector('aside')).not.toHaveAttribute('inert');
  });
});

describe('avatar', () => {
  const PICTURE = 'data:image/png;base64,AAAA';
  const OTHER = 'data:image/png;base64,BBBB';

  function picture(container: HTMLElement): HTMLImageElement {
    const element = container.querySelector('img');
    if (element === null) {
      throw new Error('no picture');
    }
    return element;
  }

  function circle(container: HTMLElement): HTMLElement {
    const element = container.querySelector<HTMLElement>('.avatar');
    if (element === null) {
      throw new Error('no avatar');
    }
    return element;
  }

  it('draws only the initials without a source', () => {
    const { container } = wrap(<Avatar name="Ana Ribeiro" />);
    expect(circle(container)).toHaveTextContent('AR');
    expect(container.querySelector('img')).toBeNull();
  });

  it('layers an empty-alt picture over the initials inside the hidden circle', () => {
    const { container } = wrap(<Avatar name="Ana Ribeiro" src={PICTURE} />);
    const element = circle(container);
    const image = element.querySelector('img');
    expect(element).toHaveAttribute('aria-hidden', 'true');
    expect(element).toHaveTextContent('AR');
    expect(image).toHaveAttribute('src', PICTURE);
    expect(image).toHaveAttribute('alt', '');
    expect(image).toHaveAttribute('draggable', 'false');
    expect(image).toHaveAttribute('decoding', 'async');
  });

  it('shows the picture only once it has loaded', () => {
    const { container } = wrap(<Avatar name="Ana Ribeiro" src={PICTURE} />);
    const image = picture(container);
    expect(image).not.toHaveClass('avatar-img-loaded');
    fireEvent.load(image);
    expect(image).toHaveClass('avatar-img-loaded');
  });

  it('drops the picture and keeps the initials when it fails to load', () => {
    const { container } = wrap(<Avatar name="Ana Ribeiro" src={PICTURE} />);
    fireEvent.error(picture(container));
    expect(container.querySelector('img')).toBeNull();
    expect(circle(container)).toHaveTextContent('AR');
  });

  it('tries again when the source changes after a failure', () => {
    const { container, rerender } = wrap(<Avatar name="Ana Ribeiro" src={PICTURE} />);
    fireEvent.error(picture(container));
    expect(container.querySelector('img')).toBeNull();
    rerender(
      <I18nProvider preference="en">
        <Avatar name="Ana Ribeiro" src={OTHER} />
      </I18nProvider>,
    );
    expect(container.querySelector('img')).toHaveAttribute('src', OTHER);
  });

  it('removes the picture when the source goes away', () => {
    const { container, rerender } = wrap(<Avatar name="Ana Ribeiro" src={PICTURE} />);
    rerender(
      <I18nProvider preference="en">
        <Avatar name="Ana Ribeiro" src={null} />
      </I18nProvider>,
    );
    expect(container.querySelector('img')).toBeNull();
  });
});
