import { afterEach, describe, expect, it, vi } from 'vitest';
import { AVATAR_MAX_FILE_BYTES, AvatarDecodeError, resizeAvatar, targetSize } from './avatarImage';

interface FakeContext {
  fillStyle: string;
  fillRect: ReturnType<typeof vi.fn>;
  drawImage: ReturnType<typeof vi.fn>;
}

function stubCanvas(): FakeContext {
  const context: FakeContext = { fillStyle: '', fillRect: vi.fn(), drawImage: vi.fn() };
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    context as unknown as CanvasRenderingContext2D,
  );
  vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((callback, type) => {
    callback(new Blob(['jpeg'], { type: type ?? '' }));
  });
  return context;
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe('targetSize', () => {
  it('keeps a picture that fits and never upscales', () => {
    expect(targetSize({ width: 1024, height: 600 })).toEqual({ width: 1024, height: 600 });
    expect(targetSize({ width: 40, height: 30 })).toEqual({ width: 40, height: 30 });
  });

  it('scales the longer side down to 1024 and keeps the ratio', () => {
    expect(targetSize({ width: 4000, height: 3000 })).toEqual({ width: 1024, height: 768 });
    expect(targetSize({ width: 3000, height: 4000 })).toEqual({ width: 768, height: 1024 });
  });

  it('never rounds a side down to nothing', () => {
    expect(targetSize({ width: 10000, height: 2 })).toEqual({ width: 1024, height: 1 });
  });
});

describe('resizeAvatar', () => {
  it('draws on white at the target size and encodes a JPEG at quality 0.9', async () => {
    const context = stubCanvas();
    const close = vi.fn();
    vi.stubGlobal(
      'createImageBitmap',
      vi.fn(() => Promise.resolve({ width: 4000, height: 3000, close })),
    );
    const toBlob = vi.spyOn(HTMLCanvasElement.prototype, 'toBlob');
    const blob = await resizeAvatar(new Blob(['png'], { type: 'image/png' }));
    expect(blob.type).toBe('image/jpeg');
    expect(toBlob).toHaveBeenCalledWith(expect.any(Function), 'image/jpeg', 0.9);
    expect(context.fillStyle).toBe('#ffffff');
    expect(context.fillRect).toHaveBeenCalledWith(0, 0, 1024, 768);
    expect(context.drawImage).toHaveBeenCalledWith(expect.anything(), 0, 0, 1024, 768);
    expect(close).toHaveBeenCalledOnce();
  });

  it('reports a file the browser cannot decode', async () => {
    stubCanvas();
    vi.stubGlobal(
      'createImageBitmap',
      vi.fn(() => Promise.reject(new Error('bad'))),
    );
    vi.stubGlobal('URL', {
      createObjectURL: vi.fn(() => 'blob:x'),
      revokeObjectURL: vi.fn(),
    });
    class BrokenImage {
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      set src(_value: string) {
        queueMicrotask(() => {
          this.onerror?.();
        });
      }
    }
    vi.stubGlobal('Image', BrokenImage);
    await expect(resizeAvatar(new Blob(['x']))).rejects.toBeInstanceOf(AvatarDecodeError);
  });

  it('asks the browser to apply the EXIF orientation when decoding', async () => {
    stubCanvas();
    const decode = vi.fn(() => Promise.resolve({ width: 40, height: 30, close: vi.fn() }));
    vi.stubGlobal('createImageBitmap', decode);
    const file = new Blob(['png'], { type: 'image/png' });
    await resizeAvatar(file);
    expect(decode).toHaveBeenCalledWith(file, { imageOrientation: 'from-image' });
  });

  it('falls back to an image element when the bitmap decoder throws', async () => {
    stubCanvas();
    vi.stubGlobal(
      'createImageBitmap',
      vi.fn(() => Promise.reject(new Error('options unsupported'))),
    );
    const revoke = vi.fn();
    vi.stubGlobal('URL', { createObjectURL: vi.fn(() => 'blob:x'), revokeObjectURL: revoke });
    class LoadedImage {
      naturalWidth = 40;
      naturalHeight = 30;
      onload: (() => void) | null = null;
      onerror: (() => void) | null = null;
      set src(_value: string) {
        queueMicrotask(() => {
          this.onload?.();
        });
      }
    }
    vi.stubGlobal('Image', LoadedImage);
    const blob = await resizeAvatar(new Blob(['png']));
    expect(blob.type).toBe('image/jpeg');
    expect(revoke).toHaveBeenCalledWith('blob:x');
  });

  it('refuses a file above the size guard before decoding it', async () => {
    const decode = vi.fn();
    vi.stubGlobal('createImageBitmap', decode);
    const huge = new Blob(['x']);
    Object.defineProperty(huge, 'size', { value: AVATAR_MAX_FILE_BYTES + 1 });
    await expect(resizeAvatar(huge)).rejects.toBeInstanceOf(AvatarDecodeError);
    expect(decode).not.toHaveBeenCalled();
  });

  it.each([
    [
      'no 2d context',
      (context: FakeContext) => {
        vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
        return context;
      },
    ],
    [
      'no encoded blob',
      (context: FakeContext) => {
        vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((callback) => {
          callback(null);
        });
        return context;
      },
    ],
    [
      'a throwing toBlob',
      (context: FakeContext) => {
        vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation(() => {
          throw new Error('boom');
        });
        return context;
      },
    ],
    [
      'a throwing drawImage',
      (context: FakeContext) => {
        context.drawImage.mockImplementation(() => {
          throw new Error('boom');
        });
        return context;
      },
    ],
  ])('turns %s into an AvatarDecodeError and releases the bitmap', async (_name, sabotage) => {
    sabotage(stubCanvas());
    const close = vi.fn();
    vi.stubGlobal(
      'createImageBitmap',
      vi.fn(() => Promise.resolve({ width: 40, height: 30, close })),
    );
    await expect(resizeAvatar(new Blob(['png']))).rejects.toBeInstanceOf(AvatarDecodeError);
    expect(close).toHaveBeenCalledOnce();
  });
});
