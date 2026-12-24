/// <reference types="vite/client" />
// The Azure architecture icons the diagram uses (see ../assets/azure-icons/README.md).

const files = import.meta.glob('../assets/azure-icons/*.svg', { query: '?raw', import: 'default', eager: true }) as Record<
  string,
  string
>;

const urls = new Map(
  Object.entries(files).map(([path, svg]) => [
    path.slice(path.lastIndexOf('/') + 1, -'.svg'.length),
    `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`
  ])
);

export const iconUrl = (name: string): string => urls.get(name) ?? urls.get('other')!;

/** The icon as a PNG, for the Visio file. */
export async function iconPng(name: string, size = 256): Promise<Uint8Array> {
  const img = new Image();
  img.src = iconUrl(name);
  await img.decode();
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const k = size / Math.max(img.width, img.height);
  canvas.getContext('2d')!.drawImage(img, (size - img.width * k) / 2, (size - img.height * k) / 2, img.width * k, img.height * k);
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, 'image/png'));
  if (!blob) throw new Error(`could not draw the ${name} icon`);
  return new Uint8Array(await blob.arrayBuffer());
}
