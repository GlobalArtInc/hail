import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApi, renderRoute } from '../test/render';

const PICTURE = new File(['png'], 'me.png', { type: 'image/png' });
const MESSAGE = "Your browser can't read this file. Choose a PNG, JPEG or WebP picture.";

interface FakeContext {
  fillStyle: string;
  fillRect: () => void;
  drawImage: () => void;
}

function stubDecoding(context: FakeContext | null, blob: Blob | null): void {
  vi.stubGlobal(
    'createImageBitmap',
    vi.fn(() => Promise.resolve({ width: 40, height: 30, close: vi.fn() })),
  );
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    context as unknown as CanvasRenderingContext2D | null,
  );
  vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((callback) => {
    callback(blob);
  });
}

function working(): FakeContext {
  return { fillStyle: '', fillRect: () => undefined, drawImage: () => undefined };
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('AvatarControl with a file the canvas cannot process', () => {
  it.each([
    ['no 2d context', null, new Blob(['jpeg'])],
    ['no encoded blob', working(), null],
    [
      'a failing drawImage',
      {
        ...working(),
        drawImage: () => {
          throw new Error('boom');
        },
      },
      new Blob(['jpeg']),
    ],
  ])('explains %s as an unreadable file and sends nothing', async (_name, context, blob) => {
    stubDecoding(context, blob);
    const prepared = createApi();
    const upload = vi.spyOn(prepared.api, 'uploadUserAvatar');
    const { user } = renderRoute('/users/usr_marcus', { prepared });
    await user.upload(await screen.findByLabelText('Upload a picture'), PICTURE);
    expect(await screen.findByText(MESSAGE)).toBeInTheDocument();
    expect(upload).not.toHaveBeenCalled();
  });
});
