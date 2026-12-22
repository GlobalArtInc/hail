import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { problem } from '../api/errors';
import { AvatarDecodeError } from '../avatarImage';
import type * as AvatarImage from '../avatarImage';
import { Avatar } from '../components/Display';
import { createApi, expectNoViolations, renderRoute } from '../test/render';

const resize = vi.hoisted(() => vi.fn());

vi.mock('../avatarImage', async (importOriginal) => {
  const original = await importOriginal<typeof AvatarImage>();
  return { ...original, resizeAvatar: resize };
});

const PICTURE = new File(['png'], 'me.png', { type: 'image/png' });
const SCALED = new Blob(['jpeg'], { type: 'image/jpeg' });

afterEach(() => {
  resize.mockReset();
});

function images(root: HTMLElement): HTMLImageElement[] {
  return [...root.querySelectorAll('img')];
}

describe('avatars in the users list', () => {
  it('shows the picture for a user with a token and initials for the others', async () => {
    renderRoute('/users');
    const table = await screen.findByRole('table', { name: 'Users' });
    const ana = within(table).getByRole('link', { name: 'Ana Ribeiro' }).closest('tr');
    const marcus = within(table).getByRole('link', { name: 'Marcus Chen' }).closest('tr');
    if (ana === null || marcus === null) {
      throw new Error('rows are rendered');
    }
    const [picture] = images(ana);
    expect(picture?.getAttribute('alt')).toBe('');
    expect(picture?.getAttribute('src')).toMatch(/^data:image\/png;base64,/);
    expect(images(marcus)).toEqual([]);
    expect(marcus.querySelector('.avatar')?.getAttribute('data-initials')).toBe('MC');
  });

  it('falls back to the initials when the picture fails to load', async () => {
    renderRoute('/users');
    const table = await screen.findByRole('table', { name: 'Users' });
    const [picture] = images(table);
    if (picture === undefined) {
      throw new Error('a picture is rendered');
    }
    const avatar = picture.closest('.avatar');
    fireEvent.error(picture);
    expect(images(table)).toHaveLength(1);
    expect(avatar?.querySelector('img')).toBeNull();
    expect(avatar?.getAttribute('data-initials')).toBe('AR');
  });
});

describe('Avatar image fallback', () => {
  it('shows the initials for a failed address and tries the next address again', () => {
    const { container, rerender } = render(<Avatar name="Ana Ribeiro" src="/a.jpg" />);
    const first = container.querySelector('img');
    expect(first?.getAttribute('src')).toBe('/a.jpg');
    if (first === null) {
      throw new Error('the first picture is rendered');
    }
    fireEvent.error(first);
    expect(container.querySelector('img')).toBeNull();
    expect(container.querySelector('.avatar')?.getAttribute('data-initials')).toBe('AR');
    rerender(<Avatar name="Ana Ribeiro" src="/b.jpg" />);
    expect(container.querySelector('img')?.getAttribute('src')).toBe('/b.jpg');
  });
});

describe('avatar controls on the user page', () => {
  it('offers a labelled file input for images and no remove button without a picture', async () => {
    const { container } = renderRoute('/users/usr_marcus');
    const input = await screen.findByLabelText('Upload a picture');
    expect(input).toHaveAttribute('type', 'file');
    expect(input).toHaveAttribute('accept', 'image/png,image/jpeg,image/webp,image/*');
    expect(screen.getByText('No picture. The apps show initials.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remove picture' })).not.toBeInTheDocument();
    await expectNoViolations(container);
  });

  it('uploads the scaled picture and shows what the server returned', async () => {
    resize.mockResolvedValue(SCALED);
    const prepared = createApi();
    const upload = vi.spyOn(prepared.api, 'uploadUserAvatar');
    const { user, container } = renderRoute('/users/usr_marcus', { prepared });
    await user.upload(await screen.findByLabelText('Upload a picture'), PICTURE);
    expect(await screen.findByText('Picture saved.')).toBeInTheDocument();
    expect(resize).toHaveBeenCalledWith(PICTURE);
    expect(upload).toHaveBeenCalledWith('usr_marcus', SCALED);
    expect(screen.getByText('The apps show this picture.')).toBeInTheDocument();
    expect(images(container)).toHaveLength(2);
    expect(screen.getByRole('button', { name: 'Remove picture' })).toBeInTheDocument();
  });

  it.each([
    [413, 'avatar_too_large', 'The picture is too large. Choose a smaller file.'],
    [
      415,
      'avatar_unsupported_format',
      "This file type isn't supported. Use a PNG, JPEG or WebP picture.",
    ],
    [
      422,
      'avatar_dimensions',
      'The picture is too small or too large. Each side must be between 16 and 4096 pixels.',
    ],
    [422, 'avatar_invalid', "The server couldn't read this picture. Try another file."],
    [503, 'avatar_busy', 'The server is busy processing pictures. Try again in a moment.'],
    [429, 'rate_limited', 'Too many requests. Wait a moment and try again.'],
    [
      500,
      'internal_error',
      'The server could not complete the request. Nothing was changed. Try again; if it keeps failing, check the server logs with the request ID below.',
    ],
  ])('explains %i %s', async (status, code, message) => {
    resize.mockResolvedValue(SCALED);
    const prepared = createApi();
    vi.spyOn(prepared.api, 'uploadUserAvatar').mockRejectedValue(problem(status, code));
    const { user } = renderRoute('/users/usr_marcus', { prepared });
    await user.upload(await screen.findByLabelText('Upload a picture'), PICTURE);
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText(message)).toBeInTheDocument();
    expect(screen.getByText('No picture. The apps show initials.')).toBeInTheDocument();
  });

  it('rejects a file the browser cannot decode without calling the server', async () => {
    resize.mockRejectedValue(new AvatarDecodeError());
    const prepared = createApi();
    const upload = vi.spyOn(prepared.api, 'uploadUserAvatar');
    const { user } = renderRoute('/users/usr_marcus', { prepared });
    await user.upload(await screen.findByLabelText('Upload a picture'), PICTURE);
    expect(
      await screen.findByText(
        "Your browser can't read this file. Choose a PNG, JPEG or WebP picture.",
      ),
    ).toBeInTheDocument();
    expect(upload).not.toHaveBeenCalled();
  });

  it('disables the controls while the upload runs', async () => {
    resize.mockResolvedValue(SCALED);
    const prepared = createApi();
    let finish: () => void = () => undefined;
    const original = prepared.api.uploadUserAvatar.bind(prepared.api);
    vi.spyOn(prepared.api, 'uploadUserAvatar').mockImplementation(
      (id, image) =>
        new Promise((resolve) => {
          finish = () => {
            resolve(original(id, image));
          };
        }),
    );
    const { user } = renderRoute('/users/usr_ana', { prepared });
    const input = await screen.findByLabelText('Upload a picture');
    await user.upload(input, PICTURE);
    expect(await screen.findByText('Saving the picture…')).toBeInTheDocument();
    expect(input).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Remove picture' })).toBeDisabled();
    finish();
    await waitFor(() => {
      expect(input).toBeEnabled();
    });
  });

  it('asks before removing, then shows the initials and moves focus to the file input', async () => {
    const { user } = renderRoute('/users/usr_ana');
    await user.click(await screen.findByRole('button', { name: 'Remove picture' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Remove the picture of Ana Ribeiro?',
    });
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.getByText('The apps show this picture.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Remove picture' }));
    const again = await screen.findByRole('alertdialog');
    await user.click(within(again).getByRole('button', { name: 'Remove picture' }));
    expect(await screen.findByText('Picture removed.')).toBeInTheDocument();
    expect(screen.getByText('No picture. The apps show initials.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Remove picture' })).not.toBeInTheDocument();
    expect(screen.getByLabelText('Upload a picture')).toHaveFocus();
    expect(document.querySelectorAll('.profile-head img')).toHaveLength(0);
  });
});
