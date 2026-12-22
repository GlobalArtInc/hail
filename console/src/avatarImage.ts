export const AVATAR_MAX_SIDE = 1024;
export const AVATAR_JPEG_QUALITY = 0.9;
export const AVATAR_MAX_FILE_BYTES = 50 * 1024 * 1024;
export const AVATAR_ACCEPT = 'image/png,image/jpeg,image/webp,image/*';

export interface PixelSize {
  width: number;
  height: number;
}

interface DecodedImage extends PixelSize {
  source: CanvasImageSource;
  release: () => void;
}

export class AvatarDecodeError extends Error {
  constructor() {
    super('the image cannot be decoded');
    this.name = 'AvatarDecodeError';
  }
}

export function isAvatarDecodeError(value: unknown): value is AvatarDecodeError {
  return value instanceof AvatarDecodeError;
}

export function targetSize(size: PixelSize, maxSide: number = AVATAR_MAX_SIDE): PixelSize {
  const longer = Math.max(size.width, size.height);
  if (longer <= maxSide) {
    return { width: size.width, height: size.height };
  }
  const scale = maxSide / longer;
  return {
    width: Math.max(1, Math.round(size.width * scale)),
    height: Math.max(1, Math.round(size.height * scale)),
  };
}

function isUsable(size: PixelSize): boolean {
  return (
    Number.isFinite(size.width) && Number.isFinite(size.height) && size.width > 0 && size.height > 0
  );
}

async function decodeBitmap(file: Blob): Promise<DecodedImage> {
  const bitmap = await createImageBitmap(file, { imageOrientation: 'from-image' });
  return {
    source: bitmap,
    width: bitmap.width,
    height: bitmap.height,
    release: () => {
      bitmap.close();
    },
  };
}

function decodeElement(file: Blob): Promise<DecodedImage> {
  const url = URL.createObjectURL(file);
  const image = new Image();
  return new Promise((resolve, reject) => {
    image.onload = () => {
      resolve({
        source: image,
        width: image.naturalWidth,
        height: image.naturalHeight,
        release: () => {
          URL.revokeObjectURL(url);
        },
      });
    };
    image.onerror = () => {
      URL.revokeObjectURL(url);
      reject(new AvatarDecodeError());
    };
    image.src = url;
  });
}

async function decode(file: Blob): Promise<DecodedImage> {
  if (typeof createImageBitmap === 'function') {
    try {
      return await decodeBitmap(file);
    } catch {
      return decodeElement(file);
    }
  }
  return decodeElement(file);
}

function encode(canvas: HTMLCanvasElement): Promise<Blob> {
  return new Promise((resolve, reject) => {
    canvas.toBlob(
      (blob) => {
        if (blob === null) {
          reject(new AvatarDecodeError());
        } else {
          resolve(blob);
        }
      },
      'image/jpeg',
      AVATAR_JPEG_QUALITY,
    );
  });
}

function draw(image: DecodedImage): Promise<Blob> {
  if (!isUsable(image)) {
    throw new AvatarDecodeError();
  }
  const size = targetSize(image);
  const canvas = document.createElement('canvas');
  canvas.width = size.width;
  canvas.height = size.height;
  const context = canvas.getContext('2d');
  if (context === null) {
    throw new AvatarDecodeError();
  }
  context.fillStyle = '#ffffff';
  context.fillRect(0, 0, size.width, size.height);
  context.drawImage(image.source, 0, 0, size.width, size.height);
  return encode(canvas);
}

export async function resizeAvatar(file: Blob): Promise<Blob> {
  if (file.size > AVATAR_MAX_FILE_BYTES) {
    throw new AvatarDecodeError();
  }
  const image = await decode(file);
  try {
    return await draw(image);
  } catch (error) {
    throw error instanceof AvatarDecodeError ? error : new AvatarDecodeError();
  } finally {
    image.release();
  }
}
