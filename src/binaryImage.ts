function sniffImageMime(bytes: Uint8Array): string {
  if (bytes.length >= 8 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) {
    return "image/png";
  }
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) {
    return "image/jpeg";
  }
  if (
    bytes.length >= 12 &&
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x45 &&
    bytes[10] === 0x42 &&
    bytes[11] === 0x50
  ) {
    return "image/webp";
  }
  if (bytes.length >= 4 && bytes[0] === 0x47 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x38) {
    return "image/gif";
  }
  return "image/png";
}

function blobToDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(typeof reader.result === "string" ? reader.result : "");
    reader.onerror = () => reject(reader.error ?? new Error("FileReader failed"));
    reader.readAsDataURL(blob);
  });
}

export async function imageSrcFromBytes(
  raw: ArrayBuffer | Uint8Array | number[],
  mimeHint?: string,
): Promise<{ src: string; isObjectUrl: boolean }> {
  const view =
    raw instanceof Uint8Array
      ? raw
      : raw instanceof ArrayBuffer
        ? new Uint8Array(raw)
        : new Uint8Array(raw);
  const bytesCopy = new Uint8Array(view.byteLength);
  bytesCopy.set(view);
  const mime = mimeHint ?? sniffImageMime(bytesCopy);
  const blob = new Blob([bytesCopy], { type: mime });
  if (window.location.protocol === "tauri:") {
    return { src: await blobToDataUrl(blob), isObjectUrl: false };
  }
  return { src: URL.createObjectURL(blob), isObjectUrl: true };
}

export function binaryPayloadLength(raw: unknown): number {
  if (raw instanceof ArrayBuffer || raw instanceof Uint8Array) return raw.byteLength;
  if (Array.isArray(raw)) return raw.length;
  return 0;
}
